//! How a via is made, as layout statements state it.

use zap_base::num::Nm;

use crate::ZoneLayer;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ViaKind {
    Through,
    /// From one outer layer to an inner one, drilled mechanically.
    Blind,
    /// Between inner layers.
    Buried,
    /// Drilled by laser through one dielectric.
    Micro,
}

impl ViaKind {
    pub const ALL: [ViaKind; 4] = [ViaKind::Through, ViaKind::Blind, ViaKind::Buried, ViaKind::Micro];

    pub fn name(self) -> &'static str {
        match self {
            ViaKind::Through => "through",
            ViaKind::Blind => "blind",
            ViaKind::Buried => "buried",
            ViaKind::Micro => "micro",
        }
    }

    pub fn named(name: &str) -> Option<ViaKind> {
        ViaKind::ALL.into_iter().find(|k| k.name() == name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fill {
    #[default]
    None,
    /// Filled with resin, paste or copper, the end not plated over.
    Filled,
    /// Filled and plated over: a flat pad (IPC-4761 type VII).
    Capped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tent {
    Open,
    /// Covered by solder mask.
    #[default]
    Tented,
    /// The hole closed with solder mask.
    Plugged,
}

/// A second drill that takes the unused end of a through via away.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BackdrillSpec {
    /// Whether the drill enters from the bottom.
    pub from_bottom: bool,
    /// The layer nearest to that face that stays connected.
    pub to: ZoneLayer,
    /// The longest barrel that may stay beyond it.
    pub stub: Nm,
}

/// A via as a track states it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ViaSpec {
    pub kind: ViaKind,
    /// The layers it joins. A through via is drilled through the whole stackup, whatever it joins.
    pub span: (ZoneLayer, ZoneLayer),
    pub fill: Fill,
    pub tent: Tent,
    pub backdrill: Vec<BackdrillSpec>,
}
