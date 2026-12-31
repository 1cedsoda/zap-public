// --- case: ok
// Declarations bound to WebAssembly exports; the file is read when the module is instantiated.
use std::units::*
use std::electrical::Net
use std::geometry::*
use std::layers::Stackup

extern module MeanderAntenna(
  f0: Frequency,
  path: Curve,
  width: Length = 0.3mm,
  ambient stackup: Stackup,
) -> [layout, body] from wasm("lib/antenna.wasm", sha256: "9f2c") {
  port feed: Net
  out f_est: Frequency
}
extern fn e_series(value: Resistance, n: Int) -> Resistance from wasm("lib/series.wasm", sha256: "77aa")

// --- case: missing_file
use std::electrical::Net
extern module Coil() -> [layout] from wasm("lib/none.wasm", sha256: "00") {
  port a: Net
}
module Main() {
  net a
  let c = Coil() { a: a } //~ error wasm.missing
}

// --- case: checksum
use std::electrical::Net
extern module Coil() -> [layout] from wasm("lib/none.wasm") { //~ error elab.missing_arg
  port a: Net
}

// --- case: content
// The body of an extern module is its signature.
use std::electrical::Net
extern module Coil() -> [layout] from wasm("lib/none.wasm", sha256: "00") {
  port a: Net
  net b //~ error kind.body
}

// --- case: kernel_source
// `from kernel` belongs to std.
extern fn secret() -> Int from kernel //~ error extern.kernel
