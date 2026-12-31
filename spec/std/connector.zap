/// Connectors of language 0.4: pin headers and connectors as collections of pins. Positional connectors are
/// arrays (`pin[0]` is pin 1 of the datasheet); a standard pinout is keyed by an enum of its signal names.

use std::units::*
use std::electrical::*
use std::conductor::conducts
use std::mech::mated
use std::model::contacts
use std::package::*
use std::symbol::Symbol

/// A single-row pin header with `n` pins. `pin[i]` is pin `i + 1`.
component PinHeader(
  symbol: Symbol = Connector,
  n: Int,
  package: Package = PinHeader { n: n },
  pitch: Length = 2.54mm,
  /// Rated current per contact.
  i_rated: Current,
) {
  port pin: [Net; n]
  contacts(pin)
}

/// A dual-row pin header with `n` pins per row. Pin `2i + 1` is `a[i]`, pin `2i + 2` is `b[i]`.
component PinHeader2(
  symbol: Symbol = Connector,
  n: Int,
  package: Package = PinHeader { rows: 2, n: n },
  pitch: Length = 2.54mm,
  i_rated: Current,
) {
  port a: [Net; n]
  port b: [Net; n]
  contacts(a)
  contacts(b)
}

/// A screw or spring terminal block with `n` positions.
component TerminalBlock(
  symbol: Symbol = Connector,
  package: Package = Unspecified,
  n: Int,
  pitch: Length = 5.08mm,
  i_rated: Current,
  v_rated: Voltage,
) {
  port pin: [Net; n]
  contacts(pin)
}

// ---- keyed by a standard pinout ----------------------------------------------------------------------------

/// Pins of the 10-pin Arm Cortex debug connector (1.27 mm, 2x5), in pin-number order.
enum CortexDebugPin {
  VTref,
  Swdio,
  Gnd3,
  Swclk,
  Gnd5,
  Swo,
  Key,
  Tdi,
  GndDetect,
  NReset,
}

/// The 10-pin Arm Cortex debug connector. `Key` has no contact in most headers; mark it `nc`.
component CortexDebug10(
  package: Package = Unspecified,
  pitch: Length = 1.27mm,
) {
  port pin: {CortexDebugPin: Net}
  contacts(pin)
}

/// Pins of a 6-pin TTL serial (FTDI-style) cable header, in pin-number order.
enum SerialCablePin {
  Gnd,
  Cts,
  Vcc,
  Txd,
  Rxd,
  Rts,
}

/// The 6-pin TTL serial cable header. `Txd` is driven by the cable, `Rxd` read by it.
component SerialCable6(
  package: Package = Unspecified,
  pitch: Length = 2.54mm,
) {
  port pin: {SerialCablePin: Net}
  contacts(pin)
}

/// Pins of a USB Type-C receptacle used for USB 2.0 only; both `Dp`/`Dn` pairs are joined by the design.
enum UsbCPin {
  Gnd,
  Vbus,
  Cc1,
  Cc2,
  Dp1,
  Dn1,
  Dp2,
  Dn2,
  Sbu1,
  Sbu2,
  Shield,
}

/// A USB Type-C receptacle wired for USB 2.0 (16 contacts; the duplicated `Gnd` and `Vbus` contacts are
/// one pin each).
component UsbC2(
  package: Package = UsbC16,
  i_rated: Current,
) {
  port pin: {UsbCPin: Net}
  contacts(pin)
}

// ---- mating (spec section 9.8) -----------------------------------------------------------------------------

/// The mating side of a plug: what fits is said by the parameters, so only an equal family and size connect.
interface PlugFace(family: String, n: Int) {
  net pin: [Net; n]
}

/// The mating side of a socket.
interface SocketFace(family: String, n: Int) {
  net pin: [Net; n]
}

/// The half with male contacts, on a board or on a cable. `contact.pin[i]` is pin `i + 1`.
component PlugConnector(
  symbol: Symbol = Connector,
  family: String,
  n: Int,
  package: Package = Unspecified,
  /// Rated current per contact.
  i_rated: Current,
) {
  port contact: PlugFace(family: family, n: n)
  contacts(contact.pin)

  gen {
    for i in 0..n {
      assert not exceeds(contact.pin[i], i_rated) because "the net's protection lets through more current than the contact is rated for"
    }
  }
}

/// The half with female contacts.
component SocketConnector(
  symbol: Symbol = Connector,
  family: String,
  n: Int,
  package: Package = Unspecified,
  /// Rated current per contact.
  i_rated: Current,
) {
  port contact: SocketFace(family: family, n: n)
  contacts(contact.pin)

  gen {
    for i in 0..n {
      assert not exceeds(contact.pin[i], i_rated) because "the net's protection lets through more current than the contact is rated for"
    }
  }
}

/// A plug in its socket: pin `i` touches pin `i`, and the nets of both sides stay apart.
module Mate(family: String, n: Int) {
  port plug: PlugFace(family: family, n: n)
  port socket: SocketFace(family: family, n: n)

  conducts(plug.pin, socket.pin)
  mated(plug: plug.pin, socket: socket.pin)
  gen {
    for i in 0..n { plug.pin[i].voltage = socket.pin[i].voltage }
  }
}
