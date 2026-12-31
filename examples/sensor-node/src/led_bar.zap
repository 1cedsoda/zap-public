use std::units::*
use std::electrical::Net
use std::i18n::text
use std::iface::Power
use std::package::*
use std::passive::Resistor
use std::parts::LtstC191kgkt

/// `n` LEDs, each through a series resistor sized from the rail voltage and the LED's forward voltage.
module LedBar(
  n: Int = 4,
  /// The LED current every part combination must give. The LTST-C191KGKT's VF spread (1.9 to 2.4 V) on a
  /// 3.3 V rail lets one resistor value hold the current to about ± 27 % at best: ± 20 % has no solution
  /// (`field.empty` on `r.value`).
  i_led: Current = 5mA ± 30%,
) title text("LED bar", zh: "LED 指示灯条") {
  port rail: Power
  port data: [Net; n]

  let led: [LtstC191kgkt; n] = LtstC191kgkt()
  // The resistor must give a current within `i_led` for every rail voltage and forward voltage the parts
  // allow: the highest current at the highest rail and lowest VF, the lowest at the opposite.
  let r: [Resistor; n] = Resistor(
    value: (rail.voltage.max - led[index].v_f.min) / i_led.max .. (rail.voltage.min - led[index].v_f.max) / i_led.min,
    package: Chip(I0402),
  )

  connect data -> r -> led -> rail.gnd

  assert n * i_led <= rail.current_max

  out i_total: Current = n * i_led
}
