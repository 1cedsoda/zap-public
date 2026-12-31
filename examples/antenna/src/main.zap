/// A printed antenna for 2.45 GHz on a four-layer board. A WebAssembly module computes its copper.

use std::units::*
use std::electrical::Net
use std::geometry::*
use std::layers::*

/// A meander monopole that starts at the start of `path` and resonates near `f0`.
extern module MeanderAntenna(
  f0: Frequency,
  path: Curve,
  width: Length = 0.5mm,
  /// From one run across the path to the next.
  pitch: Length = 1.5mm,
  /// The longest run across the path.
  reach: Length = 8mm,
  ambient stackup: Stackup,
) -> [layout] from wasm("../lib/antenna.wasm", sha256: "48e07538da5ad4da67dc3800ea3460bd9243b8a832de661bb8885136c4176a61") {
  port feed: Net
  /// The resonance of what was drawn, by a textbook formula.
  out f_est: Frequency
  out length: Length
  out depth: Length
}

board Main(f0: Frequency = 2.45GHz) {
  port rf: Net
  with stackup: Jlc04161H_7628

  let antenna = MeanderAntenna(f0: f0, path: polyline([(0mm, 0mm), (4mm, 0mm), (10mm, 6mm)])) { feed: rf }

  assert antenna.f_est / f0 in 0.98..1.02
}
