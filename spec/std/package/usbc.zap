/// USB Type-C receptacles.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Style}
use std::package::ipc::*
use std::package::drawing::*

/// A contact: its pad, the pin of `std::connector::UsbCPin` it is for, its place in the row.
struct Contact { id: String, pin: String, x: Length, wide: Bool = false }

/// From left to right, seen from above with the opening towards you.
let contacts = [
  Contact { id: "A1B12", pin: "Gnd", x: -3.2mm, wide: true },
  Contact { id: "A4B9", pin: "Vbus", x: -2.4mm, wide: true },
  Contact { id: "B8", pin: "Sbu2", x: -1.75mm },
  Contact { id: "A5", pin: "Cc1", x: -1.25mm },
  Contact { id: "B7", pin: "Dn2", x: -0.75mm },
  Contact { id: "A6", pin: "Dp1", x: -0.25mm },
  Contact { id: "A7", pin: "Dn1", x: 0.25mm },
  Contact { id: "B6", pin: "Dp2", x: 0.75mm },
  Contact { id: "A8", pin: "Sbu1", x: 1.25mm },
  Contact { id: "B5", pin: "Cc2", x: 1.75mm },
  Contact { id: "B4A9", pin: "Vbus", x: 2.4mm, wide: true },
  Contact { id: "B1A12", pin: "Gnd", x: 3.2mm, wide: true },
]

/// 16 contacts for USB 2.0, top mount, with four shield tabs and two locating pegs: the land pattern on the drawing of
/// GCT's USB4105 (revision B4, 2023-12-18). Receptacles of other makers (HRO TYPE-C-31-M-12) differ in the length of the
/// contacts and the place of the tabs.
package UsbC16Package(density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let row: [Pad; contacts.len] = pad(
    contacts[index].id, shape: rect(if contacts[index].wide then 0.6mm else 0.3mm, 1.15mm),
    at: (contacts[index].x, 3.68mm), pin: contacts[index].pin,
  )
  // The pair at the rear is longer than the one at the opening.
  let tabs: [Pad; 4] = pad(
    "S1", shape: if index < 2 then stadium(1mm, 2.1mm) else stadium(1mm, 1.8mm),
    at: (if rem(index, 2) == 0 then -4.32mm else 4.32mm, if index < 2 then 3.105mm else -1.075mm), layers: through,
    slot: (0.6mm, if index < 2 then 1.7mm else 1.4mm), pin: "Shield",
  )
  let pegs: [Pad; 2] = pad(
    "", shape: circle(0.65mm), at: (if index == 0 then -2.89mm else 2.89mm, 2.605mm), layers: through, drill: 0.65mm,
    plated: false, mask: 0mm,
  )

  let (w, h, l) = (8.94mm, 3.31mm, 7.35mm)
  let shell = body(prism(rect(w, h, at: (0mm, h / 2), radius: h / 2), along: y, from: -l / 2, to: l / 2), material: Metal)

  let seen = rect(w, l)
  footprint("USB_C_Receptacle_16P_{suffix(density)}")
  yard(row + tabs + pegs, seen, courtyard_excess(density))
  assembled(seen)
  silkscreen(row + tabs + pegs, seen, style: style)
}

/// Upright, with round ends.
fn stadium(w: Length, h: Length) -> Region { rect(w, h, radius: w / 2) }
