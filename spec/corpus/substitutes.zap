// --- case: ok
// A second source is a part with its own data (spec section 10.5). What a design names stays what it is built with until
// somebody chooses.
use std::units::*
use std::electrical::*
use std::package::{Package, Land, PadId}
use std::parts::{Ap2112k33, PartId}

component OtherLdo(
  part: PartId = PartId { manufacturer: "Acme", mpn: "LDO33" },
  package: Package = Sot23(5),
  land: Land = Land { z: 3.2mm, g: 1.6mm, x: 0.55mm },
  pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 5},
  unconnected: PadId = 4,
) for Ap2112k33 {
  port vin: Net
  port vout: Net
  port gnd: Net
  port en: Net
  out v_out: Voltage = 3.3V ± 3%
  out i_out_max: Current = 500mA
  out v_dropout: Voltage = <= 600mV
  out i_q: Current = <= 100µA
}
/// The same part with another number.
component Ap2112k33Reel for Ap2112k33 = Ap2112k33 with { part: PartId { manufacturer: "Diodes Incorporated", mpn: "AP2112K-3.3TRG2" } }

module Main() {
  net vin
  net vout
  net gnd
  let ldo = Ap2112k33() { vin: vin, vout: vout, gnd: gnd, en: vin }
  assert ldo.i_out_max >= 600mA
}

// --- case: queries
// Who asks for a part means its second sources too.
use std::units::*
use std::electrical::*
use std::parts::{Ap2112k33, Ap2112k33TechPublic}
module Main() {
  net vin
  net vout
  net gnd
  let a = Ap2112k33() { vin: vin, vout: vout, gnd: gnd, en: vin }
  let b = Ap2112k33TechPublic() { vin: vin, gnd: gnd, en: vin, vout: nc }
  assert (Ap2112k33 where true).len == 2
  assert (Ap2112k33TechPublic where true).len == 1
}

// --- case: limits
// The rules run with the limits of the part that is there.
use std::units::*
use std::electrical::*
use std::parts::{Ap2112k33, Ap2112k33TechPublic}
module Main() {
  net vin
  net gnd
  vin.voltage = 5.4V .. 5.8V
  let a = Ap2112k33() { vin: vin, gnd: gnd, en: vin, vout: nc }
  let b = Ap2112k33TechPublic() { vin: vin, gnd: gnd, en: vin, vout: nc } //~ error erc.range
}

// --- case: fit
// It stands on the pads of the other part, or it is none for it.
use std::units::*
use std::electrical::*
use std::package::{Package, Land, PadId}
use std::parts::{Ap2112k33, Usb4105, PartId}

component Turned( //~ error substitute.fit "`vout` is on pad 4, there on pad 5"
  part: PartId = PartId { manufacturer: "Acme", mpn: "TURNED" },
  package: Package = Sot23(5),
  land: Land = Land { z: 3.2mm, g: 1.6mm, x: 0.55mm },
  pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 4},
  unconnected: PadId = 5,
) for Ap2112k33 {
  port vin: Net
  port vout: Net
  port gnd: Net
  port en: Net
  out v_out: Voltage = 3.3V ± 3%
  out i_out_max: Current = 500mA
  out v_dropout: Voltage = <= 600mV
  out i_q: Current = <= 100µA
}
component Wide( //~ error substitute.fit "another `land`"
  part: PartId = PartId { manufacturer: "Acme", mpn: "WIDE" },
  package: Package = Sot23(5),
  pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 5},
  unconnected: PadId = 4,
) for Ap2112k33 {
  port vin: Net
  port vout: Net
  port gnd: Net
  port en: Net
  out v_out: Voltage = 3.3V ± 3%
  out i_out_max: Current = 500mA
  out v_dropout: Voltage = <= 600mV
  out i_q: Current = <= 100µA
}
component Bare(package: Package = Sot23(5)) for Ap2112k33 { //~ error substitute.fit "it lacks `vout`, `gnd`, `en`"
  port vin: Net
}
module Main() { net a }

// --- case: subject
// It names another component.
use std::electrical::*
module Block() { net a }
component Part for Part { port a: Net } //~ error kind.subject
component Second for Block { port a: Net } //~ error kind.subject
module Main() { net a }
