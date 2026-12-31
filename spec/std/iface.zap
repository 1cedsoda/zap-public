/// Standard interfaces: bundles of nets and fields. Every member net carries its meaning.

use std::units::*
use std::electrical::*

/// A supply rail with its return.
interface Power {
  net vcc is Supply
  net gnd is Return
  /// Voltage of `vcc` against `gnd`.
  field voltage: Voltage
  /// The most current the rail may deliver.
  field current_max: Current
  field ripple: Voltage
  voltage = vcc.voltage
}

/// A differential pair.
interface DiffPair {
  net p
  net n
  field z_diff: Impedance
  field speed: DataRate
}

interface I2C {
  net sda is I2C.sda
  net scl is I2C.scl
  field speed: Frequency = <= 1MHz
  field c_bus: Capacitance = <= 550pF
}

enum SpiMode { Mode0, Mode1, Mode2, Mode3 }

/// An SPI bus with `n_cs` chip selects; arguments stand in the type: `port spi: SPI(n_cs: 2)`.
interface SPI(n_cs: Int = 1, mode: SpiMode = Mode0) {
  net sclk is SPI.sclk
  net mosi is SPI.mosi
  net miso is SPI.miso
  net cs: [Net; n_cs] is SPI.cs
  field speed: Frequency
}

/// A UART, seen from the device that has the port.
interface UART {
  net tx is UART.tx
  net rx is UART.rx
  field baud: DataRate
}

/// JTAG (IEEE 1149.1), four wires, with an optional reset of the test logic.
interface Jtag {
  net tck is Jtag.tck
  net tms is Jtag.tms
  net tdi is Jtag.tdi
  net tdo is Jtag.tdo
  net trst: Option<Net> is Reset
  field speed: Frequency
  field v_io: Voltage
}
/// Arm Serial Wire Debug with an optional reset.
interface Swd {
  net swdio is Swd.swdio
  net swclk is Swd.swclk
  net nreset: Option<Net> is Reset
}

/// USB 2.0: the data pair and the bus power.
interface USB2 {
  d: DiffPair is Usb2Data
  vbus: Power
  field speed: DataRate = <= 480Mbps
}
