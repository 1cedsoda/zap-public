/// The electrical medium: the connection kind `Net`, its meanings, and the facts that state what pins require
/// and provide. The kernel knows none of these names (spec section 9).

use std::units::*
use std::relations::{near, loop}
use std::design::needs
use std::conductor::system_net

/// An electrical net. Every field starts open and is narrowed by what is connected and stated.
connection Net: electrical {
  /// Voltage against the net's reference ground.
  across voltage: Voltage
  /// Continuous current through the net.
  through current: Current
  field current_peak: Current
  /// The current that whatever protects the net's conductors lets through for long: the rating of a fuse or breaker,
  /// the current limit of a supply.
  field protection: Current
  /// Fundamental frequency of the signal on the net.
  field frequency: Frequency
  /// 10 to 90 percent edge time.
  field rise_time: Time
  /// Characteristic impedance of the net's copper.
  field impedance: Impedance
  // Quantities of the net's copper, known once it is routed (phase 4).
  field width: Length = routed()
  field length: Length = routed()
  field vias: Ratio = routed()
  field skew: Length = routed()
}

/// A quantity of a net that its routes decide.
extern fn routed<T>() -> T from kernel

// ---- facts ---------------------------------------------------------------------------------------------------

/// How hard a requirement is: an operating condition or an absolute maximum rating.
enum Level { operating, abs_max }

fact(circuit) struct Requirement { at: Conn, bounds: Fields<at>, level: Level, because: Option<String> }
fact(circuit) struct Provision { at: Conn, bounds: Fields<at>, because: Option<String> }
fact(circuit) struct Unavailable { at: Conn, because: String }

/// What the consumer at `at` needs of its net. Never narrows; `erc.range` and `erc.abs_max` compare.
fn require(at: Conn, key level: Level = operating, because: Option<String> = None, key ..bounds: Fields<at>) -> Requirement {
  Requirement { at, bounds, level, because }
}

/// What the source at `at` holds or delivers.
fn provide(at: Conn, because: Option<String> = None, key ..bounds: Fields<at>) -> Provision {
  Provision { at, bounds, because }
}

/// The pin must not be connected.
fn unavailable(at: Conn, because: String) -> Unavailable { Unavailable { at, because } }

// ---- protection of conductors (section 9.8) ---------------------------------------------------------------------

/// Whether the protection of the system net of `at` lets through more than `limit`. Not where no protection is stated.
fn exceeds(at: Net, limit: Current) -> Bool { (system_net(at) where protection > limit).len > 0 }

/// Whether something keeps the current of a supply within `limit`; any other system net passes.
fn is_limited(at: Net, limit: Current) -> Bool {
  (system_net(at) where is Supply).len == 0 or (system_net(at) where protection <= limit).len > 0
}

// ---- pin assignment --------------------------------------------------------------------------------------------

fact(circuit) struct PinFix { member: Conn, pin: Pin }

/// Fixes one member of an assignment to one pin.
fn pin(member: Conn, pin: Pin) -> PinFix { PinFix { member, pin } }

/// Assigns pins of `part` to the members of the interface `bundle` by their `can` sets: a solver result, pinned
/// in the lock, that counts as a connection. Only as the whole initializer of a `let`.
extern fn assign<I>(part: Instance, bundle: Interface<I>) -> I from kernel

// ---- swap groups -------------------------------------------------------------------------------------------------

fact(circuit) struct SwapGroup { group: [Subject] }

/// Each member of `group` can take the place of any other: the amplifiers of a package (`swappable(ch)`), pins of a
/// connector. The members are pins or ports of one part, a collection stands for its elements. Nothing swaps by itself:
/// the editor and `zap q swaps` propose what makes the connections shorter, and accepting it edits the source.
fn swappable(group: [Subject]) -> SwapGroup { SwapGroup { group } }

// ---- role: exactly one per net ----------------------------------------------------------------------------------

meaning Signal
meaning Supply
meaning Return
meaning Shield
meaning Earth
exclusive [Signal, Supply, Return, Shield, Earth]

// ---- nature and function of signals ------------------------------------------------------------------------------

meaning Analog: Signal
meaning Digital: Signal
meaning Clock: Digital
meaning Reset: Digital
meaning Gpio: Digital
meaning Adc: Analog
meaning Dac: Analog
/// Driven low by open-drain outputs; it needs a pull-up.
meaning OpenDrain: Digital { needs(self, PullUp) }
meaning RF: Analog
meaning Feedback: Analog
meaning Sense: Analog
/// A push-pull output. Two on one net are `erc.driver_conflict`.
meaning Output: Digital
/// A logic input: a net of inputs needs a driver (`erc.no_driver`).
meaning Input: Digital
/// The supply input of an IC.
meaning SupplyIn: Supply { needs(self, Decoupling) }

// ---- purposes: what a part is for (`purpose(r_sda, PullUp(sda))`); `self` is the part ------------------------------

meaning PullUp(of: Net) { near(self, of, prefer: lower) }
meaning PullDown(of: Net) { near(self, of, prefer: lower) }
meaning Decoupling(of: Pin) {
  near(self, of, max: 3mm, prefer: lower)
  loop(self, of, prefer: lower)
}
meaning Bulk(of: Net) { near(self, of, max: 20mm, prefer: lower) }
meaning Termination(of: Net) { near(self, of, max: 5mm, prefer: lower) }
meaning Filter(of: Net)

// ---- interference and debugging ------------------------------------------------------------------------------------

meaning Sensitive
meaning Aggressor
meaning Debug

// ---- derived from the net's fields -----------------------------------------------------------------------------------

meaning HighSpeed = nets where rise_time <= 1ns
meaning HighVoltage = nets where voltage >= 60V
meaning HighCurrent = nets where current >= 2A

// ---- buses ------------------------------------------------------------------------------------------------------------

meaning I2C {
  scl: Clock + OpenDrain { self.rise_time in <= 1000ns }
  sda: OpenDrain { self.rise_time in <= 1000ns }
}
meaning SPI { sclk: Clock, mosi: Digital, miso: Digital, cs: Digital }
meaning UART {
  tx: Digital
  rx: Digital
  rts: Digital
  cts: Digital
  pairs tx <-> rx, rts <-> cts
}
/// JTAG (IEEE 1149.1), as the target has it: `tdi` of the probe goes to `tdo` of the target.
meaning Jtag {
  tck: Clock
  tms: Digital
  tdi: Digital
  tdo: Digital
  pairs tdi <-> tdo
}
meaning Swd { swdio: Digital, swclk: Clock }
/// USB 2.0 data: what a pair must hold to carry high speed.
meaning Usb2Data: Digital {
  require(self, impedance: 90Ω ± 10%)
  require(self, length: <= 150mm)
}
