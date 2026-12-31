#import "lib.typ": *

= Reference parts <reference>

The world model is tested against parts that each break a naive model. Each is modelled completely, as Zap
source plus claims plus artifacts, and becomes a test case.

#table(
  columns: (auto, 1fr),
  [Part], [What it tests],
  [RP2040 (QFN-56)], [Many supply pins on one net, exposed pad, pin multiplexing (`can`), modes],
  [TI regulator offered in two packages with different pinouts], [Pin map keyed by part × package; orderable
    fixes the package],
  [Murata GRM capacitor], [Intensional series with open grammar positions, DC bias curve, size-dependent specs],
  [Yageo RC resistor], [Fully enumerable grammar, E-series, family alternates],
  [USB-C receptacle], [Mechanical terminals without pins, shell, `mates_with`],
  [LED (0603)], [Polarity, pin 1 against cathode marking, optical specs with conditions],
  [Crystal 3225], [Terminals for the lid, load capacitance as a requirement on the circuit],
  [ESP32 module], [Castellated pads, module as an item with an inner bill of materials, certifications],
  [Power MOSFET], [Safe operating area and thermal curves, specs that depend on temperature and pulse width],
  [Relay], [Several units (coil and contacts) in one part, isolation specs],
  [Op amp, dual], [Gates in a shared package, swappable units],
  [A part with a pinout-changing PCN], [Valid and recorded time, locks that keep the old resolution],
  [JST connector and its crimp housing], [Mating pair, cable assembly, accessories as separate orderables],
  [DIN-rail terminal block], [Cabinet scale, mechanical interface, wire ranges],
  [A part available only as a vendor download], [Taint, user import, `Degraded` and licence-pruned routes],
)

#note[Stability criterion][The model is stable when all fifteen are expressed without special cases and a
sixteenth part chosen by someone else needs no new entity or property kind.]
