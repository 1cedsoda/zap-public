/// Diode packages with two leads, the cathode on pad 1 at the left. Outlines and lands are those of Diodes Incorporated's
/// package files (SOD123, SOD323 rev. 2017-03-16, SOD523, SMA rev. 2017-03-14, SMB rev. 2019-08-30): their suggested pad layouts are the lands, so only the courtyard
/// follows the density level. `Sod123F`, `Smc`, `Smaf` and `Smbf` are nominal.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Land, Style}
use std::package::ipc::*
use std::package::drawing::*

enum SodSize { Sod123, Sod123F, Sod323, Sod523, Sma, Smb, Smc, Smaf, Smbf }

struct SodDims { name: String, span: Length, length: Length, width: Length, lead: Length, height: Length, land: Land }

fn sod_dims(size: SodSize) -> SodDims {
  match size {
    // E 2.65, He 3.65, D 1.55, b 0.57, A 1.05; pads 0.90 long, 0.95 wide, 4.05 across.
    Sod123 => SodDims {
      name: "SOD-123", span: 3.65mm, length: 2.65mm, width: 1.55mm, lead: 0.57mm, height: 1.05mm,
      land: Land { z: 4.05mm, g: 2.25mm, x: 0.95mm },
    },
    // E 1.70, D 1.30, b 0.30, A2 1.05, 2.5 over the flat leads; pads 0.59 long, 0.45 wide, 2.70 across.
    Sod323 => SodDims {
      name: "SOD-323", span: 2.5mm, length: 1.7mm, width: 1.3mm, lead: 0.3mm, height: 1.05mm,
      land: Land { z: 2.7mm, g: 1.52mm, x: 0.45mm },
    },
    // E 1.20, D 0.80, A 0.60, 1.6 over the leads; pads 0.60 long, 0.70 wide, 2.00 across.
    Sod523 => SodDims {
      name: "SOD-523", span: 1.6mm, length: 1.2mm, width: 0.8mm, lead: 0.3mm, height: 0.6mm,
      land: Land { z: 2mm, g: 0.8mm, x: 0.7mm },
    },
    // B 4.30, A 2.61, C 1.45, J 2.18, 5.20 over the leads; pads 2.50 long, 1.70 wide, 6.50 across.
    Sma => SodDims {
      name: "SMA", span: 5.2mm, length: 4.3mm, width: 2.6mm, lead: 1.45mm, height: 2.2mm,
      land: Land { z: 6.5mm, g: 1.5mm, x: 1.7mm },
    },
    // E1 4.32, D 3.62, b 2.09, A 2.25, 5.30 over the leads; pads 2.50 long, 2.30 wide, 6.80 across.
    Smb => SodDims {
      name: "SMB", span: 5.3mm, length: 4.3mm, width: 3.6mm, lead: 2.1mm, height: 2.25mm,
      land: Land { z: 6.8mm, g: 1.8mm, x: 2.3mm },
    },
    // Not from a file of Diodes: nominal dimensions with fillets of 0.3 at the toe, 0.2 at the heel and 0.15 at the sides,
    // 0.45, 0.45 and 0.15 for the SMC.
    Sod123F => SodDims {
      name: "SOD-123F", span: 3.5mm, length: 2.6mm, width: 1.6mm, lead: 0.9mm, height: 0.95mm,
      land: Land { z: 4.1mm, g: 1.7mm, x: 1.2mm },
    },
    Smc => SodDims {
      name: "SMC", span: 7.95mm, length: 6.9mm, width: 5.9mm, lead: 3mm, height: 2.3mm,
      land: Land { z: 8.85mm, g: 4.65mm, x: 3.3mm },
    },
    Smaf => SodDims {
      name: "SMAF", span: 4.65mm, length: 3.5mm, width: 2.55mm, lead: 1.45mm, height: 1.05mm,
      land: Land { z: 5.25mm, g: 2.25mm, x: 1.75mm },
    },
    Smbf => SodDims {
      name: "SMBF", span: 5.3mm, length: 4.3mm, width: 3.6mm, lead: 2.05mm, height: 1.2mm,
      land: Land { z: 5.9mm, g: 2.9mm, x: 2.35mm },
    },
  }
}

package SodPackage(size: SodSize, density: Density = Nominal, style: Style = Style {}, land: Option<Land> = None) -> [layout, body] {
  let d = sod_dims(size)
  let l = land.or(d.land)
  let shape = rounded(land_length(l), l.x)
  let p1 = pad("1", shape: shape, at: (-land_center(l), 0mm))
  let p2 = pad("2", shape: shape, at: (land_center(l), 0mm))

  let (hl, hw) = (d.length / 2, d.width / 2)
  let core = body(cuboid((-hl, -hw, 0.05mm), (hl, hw, d.height)), material: Epoxy)
  // The leads end inside the body.
  let (tip, inner, half) = (d.span / 2, hl - 0.1mm, d.lead / 2)
  let end1 = body(cuboid((-tip, -half, 0mm), (-inner, half, 0.15mm)), material: Metal)
  let end2 = body(cuboid((inner, -half, 0mm), (tip, half, 0.15mm)), material: Metal)

  let seen = rect(d.length, d.width)
  footprint("D_{d.name}_{suffix(density, land)}")
  yard([p1, p2], seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen([p1, p2], seen, pin1: true, style: style)
}
