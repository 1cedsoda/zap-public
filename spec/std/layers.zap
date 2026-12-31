/// Board roles and part roles of layers, and stackup values (spec section 12.2). Design facts name roles; only a
/// stackup value names physical layers (`L1 .. Ln`).

use std::units::*

/// The side of a board.
enum Side { top, bottom }

/// A side of the board or, in `package` and `symbol`, of the part.
enum LayerSide { top, bottom, near, far }
/// A layer by role. `near`, `far` and `near_inner` are the part roles, allowed only in `package` and `symbol`.
enum Layer {
  top, bottom,
  /// The n-th inner copper layer, counted from the top.
  inner(Int),
  near, far, near_inner(Int),
  mask(LayerSide), paste(LayerSide), silk(LayerSide), courtyard(LayerSide), fab(LayerSide), assembly(LayerSide),
  glue(LayerSide),
  outline, drill, vscore, notes,
  /// A layer a library declares.
  custom(String),
}

enum Finish { Enig, HaslLeadFree, Osp, ImmersionSilver }
/// A layer of a stackup. Without a `coverlay` the outer copper is covered with solder mask.
enum StackLayer {
  copper(weight: Length = 35µm),
  prepreg(name: String, thickness: Length, er: Ratio = 4.4),
  core(name: String, thickness: Length, er: Ratio = 4.6),
  /// The dielectric of a layer that is built up alone, thin enough for a laser.
  build_up(name: String = "Pp1080", thickness: Length = 76.4µm, er: Ratio = 3.91),
  /// A core that stays flexible. In a flexible stackup every `core` does.
  flex_core(name: String = "Polyimide", thickness: Length = 25µm, er: Ratio = 3.3),
  /// The adhesive between flexible cores.
  bondply(name: String, thickness: Length, er: Ratio = 3.5),
  /// Polyimide with its adhesive.
  coverlay(thickness: Length = 27.5µm),
}
/// Layers from the top. They are pressed at once, except the outermost `build_up` copper layers of each side, which are
/// added one by one: each step allows microvias, and vias that end on it.
struct Stackup { layers: [StackLayer], finish: Finish = Enig, flex: Bool = false, build_up: Int = 0 }

/// JLCPCB two layers, 1.6 mm.
let Jlc2L = Stackup { layers: [copper(), core(name: "FR4", thickness: 1.5mm), copper()] }
/// JLCPCB JLC04161H-7628: four layers, 1.6 mm.
let Jlc04161H_7628 = Stackup {
  layers: [
    copper(), prepreg(name: "7628", thickness: 0.2104mm), copper(weight: 15.2µm),
    core(name: "FR4", thickness: 1.065mm), copper(weight: 15.2µm), prepreg(name: "7628", thickness: 0.2104mm), copper(),
  ],
}

/// Six layers, 1.6 mm, one build-up step on each side of four layers (1+4+1): microvias `top` to `inner(1)` and
/// `inner(4)` to `bottom`, buried vias `inner(1)` to `inner(4)`.
fn Hdi6(finish: Finish = Enig) -> Stackup {
  Stackup {
    layers: [
      copper(), build_up(), copper(weight: 15.2µm), prepreg(name: "Pp2116", thickness: 0.12mm, er: 4.16),
      copper(weight: 15.2µm), core(name: "Fr4", thickness: 1.0764mm), copper(weight: 15.2µm),
      prepreg(name: "Pp2116", thickness: 0.12mm, er: 4.16), copper(weight: 15.2µm), build_up(), copper(),
    ],
    finish, build_up: 1,
  }
}
/// `Hdi6` around a flexible core between `inner(2)` and `inner(3)`, which leaves the rigid part as `Flex2`. The
/// thicknesses of the dielectrics are chosen, not from a fab.
fn RigidFlex6(finish: Finish = Enig) -> Stackup {
  Stackup {
    layers: [
      copper(), build_up(), copper(weight: 15.2µm), prepreg(name: "Pp2116", thickness: 0.12mm, er: 4.16),
      core(name: "Fr4", thickness: 0.4089mm), prepreg(name: "Pp2116", thickness: 0.12mm, er: 4.16),
      copper(weight: 12µm), flex_core(), copper(weight: 12µm),
      prepreg(name: "Pp2116", thickness: 0.12mm, er: 4.16), core(name: "Fr4", thickness: 0.4089mm),
      prepreg(name: "Pp2116", thickness: 0.12mm, er: 4.16), copper(weight: 15.2µm), build_up(), copper(),
    ],
    finish, build_up: 1,
  }
}
/// A flexible circuit of two copper layers on 25 µm polyimide, 0.1 mm with its coverlay.
fn Flex2(coverlay_thickness: Length = 27.5µm, finish: Finish = Enig) -> Stackup {
  Stackup {
    layers: [
      coverlay(thickness: coverlay_thickness), copper(weight: 12µm), flex_core(), copper(weight: 12µm),
      coverlay(thickness: coverlay_thickness),
    ],
    finish, flex: true,
  }
}
