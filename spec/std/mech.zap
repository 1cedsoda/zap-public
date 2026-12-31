/// Bodies and mechanical parts. Implied in `x.mech.zap`.

use std::units::*
use std::geometry::*
use std::electrical::Net
use std::package::Package

enum Material { Epoxy, Ceramic, Metal, Gold, Plastic, Glass, Custom(name: String) }

fact(body) struct Body { solid: Solid, material: Material, at: Point3, rot: Angle, tilt: (Angle, Angle) }
fact(body) struct Mount { subject: Instance, at: Point3, rot: Angle, tilt: (Angle, Angle) }

/// A solid of the module's body. It is turned about x and then about y by `tilt`, about z by `rot`, and then moved; the
/// axes do not turn along. An imported solid (`step(..)`) keeps the colors of its file.
fn body(
  solid: Solid, material: Material = Plastic, at: Point3 = (0mm, 0mm, 0mm), rot: Angle = 0deg,
  tilt: (Angle, Angle) = (0deg, 0deg),
) -> Body {
  Body { solid, material, at, rot, tilt }
}
/// Puts a child into the 3D frame of the module (a board on its standoffs), turned as in `body`.
fn place(subject: Instance, at: Point3, rot: Angle = 0deg, tilt: (Angle, Angle) = (0deg, 0deg)) -> Mount {
  Mount { subject, at, rot, tilt }
}

/// Where a connector meets its other half, in the frame of the part: the origin in the middle of the face, z towards the
/// other half, x from contact 1 to the last one.
fact(any) struct MatingFace { at: Point3, rot: Angle, tilt: (Angle, Angle) }
/// Two connectors that are in each other, by the nets of their contacts in order.
fact(any) struct Mated { plug: [Conn], socket: [Conn] }

/// States the mating face of a connector, in its `package` module or in the component. `tilt` and `rot` turn as in `body`: a
/// plug from the side at the lower edge (-y) is `tilt: (90deg, 0deg)`.
fn mating_face(at: Point3, rot: Angle = 0deg, tilt: (Angle, Angle) = (0deg, 0deg)) -> MatingFace {
  MatingFace { at, rot, tilt }
}
/// The plug whose contacts are on the nets `plug` is in the socket whose contacts are on `socket`, so one of them says where
/// the other stands. `Mate` of `std::connector` states it.
fn mated(plug: [Conn], socket: [Conn]) -> Mated { Mated { plug, socket } }

/// A mounting hole for a screw, M3 (3.2 mm, non-plated) by default.
component MountingHole(package: Package = MountingHole { drill: 3.2mm, pad: 0mm }) {}

/// A plated mounting hole with a pad on both sides, to ground the enclosure through the screw: `{ p: gnd }`.
component PlatedMountingHole(package: Package = MountingHole { drill: 3.2mm, pad: 6mm }) {
  port p: Net
}

/// A fiducial: the mark a placement machine finds the board by, 1 mm of copper in 2 mm without solder mask. Three on each
/// assembled side, as far apart as the board allows and not in one line. No stage has to name it.
component Fiducial(package: Package = Fiducial { d: 1mm, clear: 2mm }) {}
