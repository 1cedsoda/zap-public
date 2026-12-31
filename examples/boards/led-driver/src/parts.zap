/// The LED driver and the inductor of its channels.

use std::units::*
use std::electrical::*
use std::model::induces
use std::package::{Package, PadId}
use std::parts::PartId
use std::symbol::Symbol
use shop::packages::Sot89x5

/// PowTech PT4115: a step-down LED driver with a hysteretic control, 6 V to 30 V, up to 1.2 A. `csn` measures the current of the
/// string at a resistor from `vin`, `sw` pulls the inductor to ground. Datasheet Rev EN_2.9.
component Pt4115(
  symbol: Symbol = Box { left: [[vin], [csn], [dim]], right: [[sw]], bottom: [[gnd]] },
  part: PartId = PartId {
    manufacturer: "PowTech",
    mpn: "PT4115B89E",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_1810121830_PowTech-CR-PowTech-Shanghai-PT4115B89E_C84512.pdf",
    source: Datasheet,
  },
  package: Package = Custom(Sot89x5()),
  pads: {Pin: PadId} = {sw: 1, gnd: [2, 6], dim: 3, csn: 4, vin: 5},
) {
  port vin: Net is Supply
  port gnd: Net is Return
  port sw: Net
  port csn: Net
  port dim: Net

  require(vin, voltage: -0.3V .. 45V, level: abs_max, because: "ds absolute maximum ratings, VIN")
  require(vin, voltage: 6V .. 30V, because: "ds recommended operating range, VIN")
  require(dim, voltage: -0.3V .. 6V, level: abs_max, because: "ds absolute maximum ratings, DIM")

  /// The mean voltage between `vin` and `csn`, type A.
  out v_sense: Voltage = 95mV .. 101mV because "ds electrical characteristics, VCSN, A type"
  /// Of the current, up and down.
  out hysteresis: Ratio = 0.15 because "ds electrical characteristics, VCSN_hys, typical"
  out i_sw_max: Current = 1.2A because "ds electrical characteristics, ISWmean"
}

/// Sunlord SWPA6045S680MT: 68 µH, 6 x 6 x 4.5 mm. Catalog SWPA series, with its land pattern (a 2.8, b 1.7, c 5.7 mm).
component Swpa6045s680(
  symbol: Symbol = Inductor,
  part: PartId = PartId {
    manufacturer: "Sunlord",
    mpn: "SWPA6045S680MT",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2310251551_Sunlord-SWPA6045S680MT_C53663.pdf",
    source: Datasheet,
  },
  package: Package = PowerInductor { side: 6mm, height: 4.5mm, gap: 2.8mm, length: 1.7mm, width: 5.7mm },
) {
  port a: Net
  port b: Net

  induces(a, b, inductance: value, series: dcr)

  out value: Inductance = 68µH ± 20% because "ds specifications, inductance"
  out dcr: Resistance = <= 376mΩ because "ds specifications, DC resistance, max"
  out i_sat: Current = 1.2A because "ds specifications, saturation current, max column"
  out i_rated: Current = 1A because "ds specifications, heat rating current, max column"
}
