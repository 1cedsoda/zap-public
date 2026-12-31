// `part_7qff9c872hcbngw8fv0tntsv8h` of the library "zapsourcing", as Zap source. Licence: no redistribution.
use std::design::{ limits, provenance }
use std::electrical::*
use std::model::{ regulates }
use std::package::*
use std::parts::PartId
use std::symbol::*
use std::units::*

/// 600mA low dropout linear regulator, with enable pin, 3.8V-6V input voltage range, 3.3V fixed positive output, SOT-23-5
/// Datasheet: https://example.com/a.pdf
component AP2112K_3_3TRG1_Diodes_Incorporated(
  value: String = "AP2112K_3_3TRG1_Diodes_Incorporated",
  part: PartId = PartId { manufacturer: "Diodes Incorporated", mpn: "AP2112K-3.3TRG1", datasheet: "https://example.com/a.pdf" },
  package: Package = Sot23(5),
  pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 5},
  unconnected: PadId = 4,
  symbol: Symbol = Box { left: [[vin, en]], right: [[vout]], bottom: [[gnd]] },
) {
  // What the pins mean is a guess, from the pin types and names of the library.
  port vin: Net is SupplyIn
  port gnd: Net is Return
  port en: Net is Input
  port vout: Net is Supply

  require(vin, voltage: <= 6.5V, level: abs_max, because: "ds page 3: Supply Voltage \"VCC\"")
  require(vin, voltage: 2.5V .. 6V, because: "ds page 3: Supply Voltage \"VCC\"")
  provide(vout, voltage: Range { nominal: 3.3V }, current: <= 600mA, because: "ds page 8: Output Voltage; ds page 8: Output Current")
  regulates(vin, vout, gnd, voltage: Range { nominal: 3.3V }, quiescent: >= 0A, dropout: >= 0V, limit: <= 600mA)

  // Left out, look it up before you rely on it:
  // dropout_voltage.typical 250 mV: only jlcpcb states it

  limits(datasheet("ds page 3"))
  provenance(
    source: "zapsourcing", id: "part_7qff9c872hcbngw8fv0tntsv8h",
    url: "https://example.com/a.pdf",
    licence: "no redistribution", fetched: 2026-12-29,
    hash: "sha256:4ac0510c19f7f84287cc4b665a831fbb7b1766062b78565528c26b7e9906a8c8",
    status: imported,
  )
}
