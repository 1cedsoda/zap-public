/// The converter and its inductor as this board uses them.

use std::units::*
use std::electrical::*
use std::model::induces
use std::package::{Package, PadId}
use std::parts::PartId
use std::symbol::Symbol

/// Texas Instruments TPS54331: a 3.5 V to 28 V, 3 A, 570 kHz step-down converter with an external diode, in SOIC-8 (D).
/// Datasheet SLVS839H (revised October 2023).
component Tps54331(
  part: PartId = PartId {
    manufacturer: "Texas Instruments",
    mpn: "TPS54331DR",
    datasheet: "https://www.ti.com/lit/ds/symlink/tps54331.pdf",
    source: Datasheet,
  },
  package: Package = Soic(8),
  symbol: Symbol = Box { left: [[vin], [en], [ss]], right: [[boot, ph], [vsense], [comp]], bottom: [[gnd]] },
  pads: {Pin: PadId} = {boot: 1, vin: 2, en: 3, ss: 4, vsense: 5, comp: 6, gnd: 7, ph: 8},
) {
  port vin: Net is Supply
  port gnd: Net is Return
  port en: Net
  port ss: Net
  port comp: Net
  port vsense: Net is Feedback
  port boot: Net
  port ph: Net

  require(vin, voltage: -0.3V .. 30V, level: abs_max, because: "ds 6.1 absolute maximum ratings, VIN")
  require(vin, voltage: 3.5V .. 28V, because: "ds 6.3 recommended operating conditions")

  out v_ref: Voltage = Range { min: 772mV, max: 828mV, nominal: 800mV } because "ds 6.5, voltage reference"
  out i_out_max: Current = 3A because "ds 8.1, IO maximum"
  out i_limit: Current = >= 3.5A because "ds 6.5, current-limit threshold, min"
  /// Only typical.
  out f_sw: Frequency = 570kHz because "ds 6.6, switching frequency"
  out v_enable: Voltage = <= 1.35V because "ds 6.5, enable threshold, max"
}

/// Sunlord SWPA6045S6R8MT: 6.8 µH, 6 x 6 x 4.5 mm. Catalog SWPA series, revised May 2023, with its land pattern (a 2.8, b
/// 1.7, c 5.7 mm).
component Swpa6045s6r8(
  symbol: Symbol = Inductor,
  part: PartId = PartId {
    manufacturer: "Sunlord",
    mpn: "SWPA6045S6R8MT",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2310251551_Sunlord-SWPA6045S6R8MT_C57254.pdf",
    source: Datasheet,
  },
  package: Package = PowerInductor { side: 6mm, height: 4.5mm, gap: 2.8mm, length: 1.7mm, width: 5.7mm },
) {
  port a: Net
  port b: Net

  induces(a, b, inductance: value, series: dcr)

  out value: Inductance = 6.8µH ± 20% because "ds specifications, inductance"
  out dcr: Resistance = <= 40mΩ because "ds specifications, DC resistance, max"
  out i_sat: Current = 3.9A because "ds specifications, saturation current, max column"
  out i_rated: Current = 3A because "ds specifications, heat rating current, max column"
}
