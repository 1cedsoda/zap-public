/// Dimensions, prefixes and units of language 0.4 (spec/spec.md section 5). Scales written with decimal
/// literals are exact rationals.

// ---- base dimensions (SI, plus the angle as its own base) ----------------------------------------------------
// A `dim` without a definition is a new base dimension.

dim Length
dim Mass
dim Time
dim Current
dim Temperature
dim Amount
dim Luminosity
/// Angles are a base dimension, so an angle never mixes with a plain ratio by accident.
dim Angle
/// Money; the scale of a currency other than the reference is an input of the build (`Context.rates`).
dim Money

// ---- derived dimensions ------------------------------------------------------------------------------------

/// Dimensionless: ratios, gains, tolerances. A bare decimal such as `0.5` is a `Ratio`.
dim Ratio = 1

dim Area = Length^2
dim Volume = Length^3
dim Velocity = Length / Time
dim Acceleration = Length / Time^2
dim Force = Mass * Length / Time^2
dim Pressure = Force / Area
dim Energy = Force * Length
/// The same vector as `Energy`, hence the same type; the name documents intent.
dim Torque = Force * Length
/// Power in the physical sense (W). See the module docs for why it is not called `Power`.
dim Wattage = Energy / Time
dim Frequency = 1 / Time
/// The same vector as `Frequency`; bit rates and baud rates.
dim DataRate = 1 / Time
dim AngularVelocity = Angle / Time

dim Charge = Current * Time
dim Voltage = Wattage / Current
dim Resistance = Voltage / Current
/// Characteristic and differential impedance are resistances by dimension.
dim Impedance = Voltage / Current
dim Conductance = Current / Voltage
dim Capacitance = Charge / Voltage
dim Inductance = Voltage * Time / Current
dim MagneticFlux = Voltage * Time
dim MagneticFluxDensity = MagneticFlux / Area

/// Edge rate of a voltage (`10V / 1µs`).
dim SlewRate = Voltage / Time
/// Edge rate of a current (`1A / 1µs`).
dim CurrentSlewRate = Current / Time
/// Kelvin per watt, junction to ambient and the like.
dim ThermalResistance = Temperature / Wattage
/// Relative change per kelvin (`50ppm / 1K`).
dim TemperatureCoefficient = 1 / Temperature
/// Candela times steradian: lumen.
dim LuminousFlux = Luminosity * Angle^2

// ---- prefixes ----------------------------------------------------------------------------------------------

/// The SI prefixes used in electronics. `d`, `da`, `h` and the very large or small ones are left out: they
/// would make suffixes such as `dB` or `h` read as prefix and unit. `µ` (U+00B5) is canonical, `μ` (U+03BC)
/// and `u` are its other spellings.
prefixes Si = {
  f: 1e-15,
  p: 1e-12,
  n: 1e-9,
  µ: 1e-6,
  μ: 1e-6,
  u: 1e-6,
  m: 1e-3,
  c: 1e-2,
  k: 1e3,
  M: 1e6,
  G: 1e9,
  T: 1e12,
}

// ---- SI base units -----------------------------------------------------------------------------------------

unit m: Length = 1 prefixes Si
/// The coherent unit of mass is the kilogram; `g` is a thousandth of it and takes the prefixes (`kg`, `mg`).
unit g: Mass = 0.001 prefixes Si
unit s: Time = 1 prefixes Si
unit A: Current = 1 prefixes Si
unit K: Temperature = 1 prefixes Si
unit mol: Amount = 1 prefixes Si
unit cd: Luminosity = 1 prefixes Si

// ---- electrical units --------------------------------------------------------------------------------------

unit V: Voltage = 1 prefixes Si
unit Ω: Resistance = 1 prefixes Si
/// U+2126 OHM SIGN, the second Unicode spelling.
unit Ω = Ω
unit Ohm = Ω
unit S: Conductance = 1 prefixes Si
unit F: Capacitance = 1 prefixes Si
unit H: Inductance = 1 prefixes Si
unit Hz: Frequency = 1 prefixes Si
/// Bits per second (`115.2kbps`, `480Mbps`); a `Frequency` by dimension.
unit bps: DataRate = 1 prefixes Si
unit W: Wattage = 1 prefixes Si
unit J: Energy = 1 prefixes Si
unit Wh: Energy = 3600 prefixes Si
unit C: Charge = 1 prefixes Si
/// Ampere hours, the capacity of a cell (`2.2Ah`, `500mAh`).
unit Ah: Charge = 3600 prefixes Si
unit Wb: MagneticFlux = 1 prefixes Si
unit T: MagneticFluxDensity = 1 prefixes Si

// ---- time beyond seconds -----------------------------------------------------------------------------------

unit min: Time = 60
unit h: Time = 3600

// ---- mechanical units --------------------------------------------------------------------------------------

unit N: Force = 1 prefixes Si
unit Pa: Pressure = 1 prefixes Si
unit Nm: Torque = 1 prefixes Si
/// Square metres and square millimetres (wire cross sections: `1.5mm2`). Neither takes prefixes, so `mm2`
/// is one unit and never milli-(square metre).
unit m2: Area = 1
unit mm2: Area = 0.000001
/// A thousandth of an inch, the PCB unit.
unit mil: Length = 0.0000254
unit inch: Length = 0.0254

// ---- angles ------------------------------------------------------------------------------------------------

/// The coherent unit of an angle is the degree, so quarter turns are exact. `rad` has an approximate scale.
unit °: Angle = 1
unit deg = °
unit rad: Angle = 180 / 3.14159265358979323846264338327950288 prefixes Si

// ---- ratios ------------------------------------------------------------------------------------------------

unit %: Ratio = 0.01
unit ppm: Ratio = 0.000001
unit ppb: Ratio = 0.000000001

// ---- affine and logarithmic units ------------------------------------------------------------------------------

/// Degrees Celsius: `25degC` is exactly 298.15 K. A tolerance around it is a difference (`25degC ± 5degC`).
unit °C: Temperature = 1 offset 273.15
unit degC = °C
/// `x dB` is the power ratio 10^(x/10); `x dBV` a level against 1 V. Both have approximate bounds.
unit dB: Ratio = log(per: 10, reference: 1)
unit dBm: Wattage = log(per: 10, reference: 1mW)
unit dBV: Voltage = log(per: 20, reference: 1V)

// ---- money -------------------------------------------------------------------------------------------------------

unit USD: Money = 1
unit EUR: Money = rate
unit CNY: Money = rate
