// --- case: declared
// `dim`, `prefixes`, `unit` with a scale, an alias, an offset and a logarithm.
dim Length
dim Time
dim Temperature
dim Ratio = 1
dim Speed = Length / Time
prefixes Small = { m: 1e-3, u: 1e-6 }
unit m: Length = 1 prefixes Small
unit s: Time = 1 prefixes Small
unit mil: Length = 0.0000254
unit metre = m
unit K: Temperature = 1
unit degC: Temperature = 1 offset 273.15
unit dB: Ratio = log(per: 10, reference: 1)

module Main() {
  let v: Speed = 3mm / 2ms
  assert v == 1.5m / 1s
  assert 1metre == 1000mm
  assert 1000mil == 0.0254m
  assert 25degC == 298.15K
  assert 20dB in 99.999 .. 100.001
}

// --- case: affine_tolerance
// A tolerance around an affine unit is a difference.
use std::units::*

module Main() {
  assert same(25degC ± 5degC, Range { min: 293.15K, max: 303.15K, nominal: 298.15K })
}

// --- case: unknown
use std::units::*
let x = 3foo //~ error units.unknown

// --- case: ambiguous
use std::units::*
unit mi: Length = 1609.344 prefixes Si
unit nmi: Length = 1852
let d = 1nmi //~ error units.ambiguous

// --- case: mismatch
use std::units::*
let sum = 1V + 1A //~ error units.mismatch
let i: Current = 3V //~ error units.mismatch

// --- case: no_rate
// A currency without a rate in the context has no scale.
use std::units::*

module Main() {
  let price = 1EUR + 1USD //~ error units.no_rate
}
