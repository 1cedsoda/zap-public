// --- case: ok
// Structs with defaults, the three variant forms, generics, aliases, `Option`, maps, tuples.
use std::units::*

struct Cell { v: Voltage, n: Int = 1 }
struct Pair<T> { a: T, b: T }
enum Supply { Usb, Bench(Voltage), Mains { v: Voltage, f: Frequency = 50Hz }, pack(cells: Int, v: Voltage = 3.7V) }
type Volts = [Voltage]

fn nominal(s: Supply) -> Voltage {
  match s {
    Usb => 5V
    Bench(v) => v
    Mains { v, .. } => v
    pack(cells: n, v: v) => n * v
  }
}

module Main() {
  let c = Cell { v: 3.7V }
  let d = c with { n: 2 }
  let p = Pair { a: 1V, b: 2V }
  let list: Volts = [nominal(Usb), nominal(Bench(12V)), nominal(Mains { v: 230V }), nominal(pack(cells: 2))]
  let limits: {String: Voltage} = {"low": 1V, "high": 2V}
  let some: Option<Voltage> = 3V
  let none: Option<Voltage> = None
  let (x, y) = (1, 2)
  assert d.n == 2 and d.v == 3.7V
  assert p.a + p.b == 3V
  assert list[3] == 7.4V
  assert limits["high"] == 2V
  assert some.or(1V) == 3V and none.or(1V) == 1V
  assert if x < y then true else false
}

// --- case: struct_fields
use std::units::*
struct Cell { v: Voltage, n: Int = 1 }
let a = Cell { n: 1 } //~ error type.missing_field
let b = Cell { v: 1V, m: 1 } //~ error type.unknown_field
let c = Cell { v: 1 } //~ error type.mismatch

// --- case: match_coverage
use std::units::*
enum Chem { LiIon, NiMH, Lead }

fn volts(c: Chem) -> Voltage {
  match c { //~ error match.non_exhaustive
    LiIon => 3.7V
    NiMH => 1.2V
  }
}
fn odd(c: Chem) -> Int {
  match c {
    _ => 1
    Lead => 2 //~ warning match.unreachable
  }
}

// --- case: open_choice
// A choice of variants for an enum parameter is left to selection; a structural use of it comes too early.
use std::units::*
use std::electrical::Net
use std::passive::{Capacitor, Dielectric, TestPoint}

module Main() {
  port a: Net
  port b: Net
  let c = Capacitor(value: 1µF, dielectric: X7R | C0G) { a: a, b: b }
  when c.dielectric == X7R { //~ error phase.too_late
    let t = TestPoint() { p: a }
  }
}

// --- case: wrong_type
use std::units::*
let n: Int = "four" //~ error type.mismatch
let m = 3V.volts //~ error type.unknown_member
