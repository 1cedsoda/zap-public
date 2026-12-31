use zap_base::num::Nm;

use crate::Items;
use zap_base::color::Rgba;

/// Names a layer within one scene. The producer chooses ids; they must stay the same for the same physical
/// layer across rebuilds so consumers can keep per-layer caches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LayerId(pub u32);

/// What a layer is for (docs/07-layout.typ, "Roles"). In a scene the roles are already bound to physical
/// layers, so the side is part of the layer, not of the role.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LayerRole {
    Copper,
    Mask,
    Paste,
    Silk,
    Courtyard,
    Fab,
    Assembly,
    Glue,
    Outline,
    DrillPlated,
    DrillUnplated,
    Route,
    VScore,
    Dimension,
    Notes,
    /// Schematic sheets and other views that are not a physical stackup.
    Drawing,
    /// A role declared by a library (`layer role Stiffener`), by its declared name.
    Custom(String),
}

/// One layer: how it is shown and what is on it. Items are drawn in the order they appear in `items`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Layer {
    pub name: String,
    pub role: LayerRole,
    /// Color of items whose style does not set one.
    pub color: Rgba,
    pub visible: bool,
    /// Draw order: higher is drawn later, on top. Ties are broken by [`LayerId`].
    pub z: i32,
    /// Height of the layer's plane in 3D (from the stackup); ignored in 2D.
    pub elevation: Nm,
    /// How far the layer's colors are faded into the scene's background, 0 (not at all) to 255 (gone): what
    /// lies outside a focus. A renderer keeps the layer's geometry when only this changes; SVG and PDF
    /// ignore it.
    pub dim: u8,
    pub items: Items,
}

impl Layer {
    /// An empty, visible layer at elevation zero.
    pub fn new(name: impl Into<String>, role: LayerRole, color: Rgba, z: i32) -> Layer {
        Layer {
            name: name.into(),
            role,
            color,
            visible: true,
            z,
            elevation: Nm::ZERO,
            dim: 0,
            items: Items::default(),
        }
    }
}
