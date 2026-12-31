/// Conductors: what carries a connection from one net to the next (spec section 9.8). A net ends at the pins of a
/// part; a contact, a terminal, a wire or the core of a cable joins it to a net on the other side, and the nets joined
/// like this are one system net. Nothing here knows a medium: a heat pipe conducts as a wire does.

use std::units::*

/// What a conductor is: `contact` and `terminal` belong to a part, `wire` and `core` are laid between parts.
enum ConductorKind { contact, terminal, wire, core }

/// Colours of insulation, as IEC 60757 lists them.
enum WireColor { Black, Brown, Red, Orange, Yellow, Green, Blue, Violet, Grey, White, Pink, Turquoise, GreenYellow }

fact(circuit) struct Conductor {
  a: Conn, b: Conn, kind: ConductorKind, section: Option<Area>, length: Option<Length>, color: Option<WireColor>,
}

/// The nets at `a` and `b` stay two nets and are joined by a conductor.
fn conducts(
  a: Conn, key b: Conn, kind: ConductorKind = contact, section: Option<Area> = None, length: Option<Length> = None,
  color: Option<WireColor> = None,
) -> Conductor {
  Conductor { a, b, kind, section, length, color }
}

/// The net of `of` and every net that conductors join to it, over any number of them.
extern fn system_net(of: Conn) -> Set<Conn> from kernel
