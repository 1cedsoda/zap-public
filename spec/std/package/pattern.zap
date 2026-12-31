/// Which `package` module makes the land pattern behind a `Package`.

use std::units::*
use std::package::*
use std::package::capacitor::*
use std::package::chip::*
use std::package::crystal::*
use std::package::diode::*
use std::package::general::*
use std::package::gullwing::*
use std::package::header::*
use std::package::hole::*
use std::package::inductor::*
use std::package::nolead::*
use std::package::placeholder::*
use std::package::power::*
use std::package::terminal::*
use std::package::usbc::*

/// The land pattern of a part with `pins` pins. `land` and `height` are what the part states about itself, for the families
/// that compute them. `None` for a footprint by name, which a tool has.
fn pattern(
  of: Package,
  pins: Int = 0,
  density: Density = Nominal,
  land: Option<Land> = None,
  height: Option<Length> = None,
  style: Style = Style {},
) -> Option<module(kind: package)> {
  match of {
    Unspecified => PlaceholderPackage(pins: pins),
    Chip(size) => ChipPackage(kind: Resistor, size: size, density: density, style: style, land: land, height: height),
    ChipCap(size) => ChipPackage(kind: Capacitor, size: size, density: density, style: style, land: land, height: height),
    Sot23(n) => Sot23Package(pins: n, density: density, style: style, land: land),
    Sot223 => Sot223Package(density: density, style: style, land: land),
    Sot223Tab2 => Sot223Package(tab: 2, density: density, style: style, land: land),
    Sod123 => SodPackage(size: Sod123, density: density, style: style, land: land),
    Sod123F => SodPackage(size: Sod123F, density: density, style: style, land: land),
    Sod323 => SodPackage(size: Sod323, density: density, style: style, land: land),
    Sod523 => SodPackage(size: Sod523, density: density, style: style, land: land),
    Sma => SodPackage(size: Sma, density: density, style: style, land: land),
    Smb => SodPackage(size: Smb, density: density, style: style, land: land),
    Smc => SodPackage(size: Smc, density: density, style: style, land: land),
    Smaf => SodPackage(size: Smaf, density: density, style: style, land: land),
    Smbf => SodPackage(size: Smbf, density: density, style: style, land: land),
    Tssop(n) => TssopPackage(pins: n, density: density, style: style, land: land),
    Dfn { pins: n, width, length, pitch, ep_width, ep_length, terminal } => DfnPackage(
      pins: n, width: width, length: length, pitch: pitch, ep_width: ep_width, ep_length: ep_length, short: terminal,
      density: density, style: style, land: land,
    ),
    Soic(n) => SoicPackage(pins: n, density: density, style: style, land: land),
    SoicEp8 { ep_width, ep_length } => SoicEp8Package(
      ep_width: ep_width, ep_length: ep_length, density: density, style: style, land: land,
    ),
    Qfn { pins: n, body, pitch, ep } => QfnPackage(
      pins: n, size: body, pitch: pitch, ep: ep, density: density, style: style, land: land,
    ),
    GullWing { pins: n, width, length, pitch, span, foot, lead, height, ep_width, ep_length } => GullWingPackage(
      pins: n, width: width, length: length, pitch: pitch, span: span, foot: foot, lead_width: lead, height: height,
      ep_width: ep_width, ep_length: ep_length, density: density, style: style, land: land,
    ),
    Qfp { pins: n, width, length, pitch, span, foot, lead, height, ep_width, ep_length } => QfpPackage(
      pins: n, width: width, length: length, pitch: pitch, span: span, foot: foot, lead_width: lead, height: height,
      ep_width: ep_width, ep_length: ep_length, density: density, style: style, land: land,
    ),
    QuadNoLead { pins: n, width, length, pitch, ep_width, ep_length } => QuadNoLeadPackage(
      pins: n, width: width, length: length, pitch: pitch, ep_width: ep_width, ep_length: ep_length, density: density, style: style,
    ),
    Sot89(n) => Sot89Package(pins: n, density: density, style: style),
    To263 { tab } => PowerTabPackage(d: to263_dims, tab: tab, density: density, style: style),
    PinHeader { rows, n, pitch } => PinHeaderPackage(rows: rows, n: n, pitch: pitch, density: density, style: style),
    UsbC16 => UsbC16Package(density: density, style: style),
    To252 => To252Package(density: density, style: style),
    To252Tab4 => PowerTabPackage(d: to252_dims, tab: 4, density: density, style: style),
    Crystal3225 => Crystal3225Package(density: density, style: style),
    Crystal { pins: n, length, width, height, land_length, land_width, x, y } => CrystalPackage(
      pins: n, length: length, width: width, height: height, land_length: land_length, land_width: land_width, x: x, y: y,
      density: density, style: style,
    ),
    ScrewTerminal(n) => ScrewTerminalPackage(n: n, density: density, style: style),
    JstPhSide(n) => JstPhSidePackage(n: n, density: density, style: style),
    AluminumCan { diameter, height, base, gap, terminal, lead } => AluminumCanPackage(
      diameter: diameter, height: height, base: base, gap: gap, terminal: terminal, lead: lead, density: density, style: style,
    ),
    PowerInductor { side, height, gap, length, width } => PowerInductorPackage(
      side: side, height: height, gap: gap, length: length, width: width, density: density, style: style,
    ),
    MountingHole { drill, pad } => MountingHolePackage(drill: drill, pad: pad, style: style),
    Fiducial { d, clear } => FiducialPackage(d: d, clear: clear),
    SpringProbe { drill, land, reach } => SpringProbePackage(drill: drill, land: land, reach: reach),
    MouseBites { n, drill, pitch } => MouseBitesPackage(n: n, drill: drill, pitch: pitch),
    Fixed(_) => None,
    Custom(m) => m,
  }
}
