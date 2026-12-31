//! The colors of a real board and its parts, for the 3D view and for STEP files.

use zap_base::color::Rgba;

use crate::footprint::Material;
use crate::stack::{StackKind, StiffenerMaterial};

pub const BOARD_COLOR: Rgba = Rgba::opaque(24, 87, 40);
/// Polyimide coverlay, the face of a flexible region.
pub const COVERLAY_COLOR: Rgba = Rgba::opaque(168, 98, 24);
/// A stiffener of FR4 without solder mask.
pub const STIFFENER_COLOR: Rgba = Rgba::opaque(196, 184, 132);
pub const PART_COLOR: Rgba = Rgba::opaque(40, 40, 40);
pub const CERAMIC_COLOR: Rgba = Rgba::opaque(196, 164, 120);
pub const METAL_COLOR: Rgba = Rgba::opaque(200, 200, 205);
pub const GOLD_COLOR: Rgba = Rgba::opaque(212, 175, 55);
pub const PLASTIC_COLOR: Rgba = Rgba::opaque(48, 48, 54);
pub const GLASS_COLOR: Rgba = Rgba::opaque(170, 200, 210);
/// What an imported model shows where its file states no color.
pub const MODEL_COLOR: Rgba = Rgba::opaque(150, 152, 158);

/// The color of the bare board of a kind of stackup.
pub fn slab_color(kind: StackKind) -> Rgba {
    match kind {
        StackKind::Rigid => BOARD_COLOR,
        StackKind::Flex => COVERLAY_COLOR,
    }
}

pub fn stiffener_color(material: StiffenerMaterial) -> Rgba {
    match material {
        StiffenerMaterial::Fr4 => STIFFENER_COLOR,
        StiffenerMaterial::Polyimide => COVERLAY_COLOR,
        StiffenerMaterial::Steel => METAL_COLOR,
    }
}
/// The color of a body material.
pub fn material_color(material: Material) -> Rgba {
    match material {
        Material::Epoxy => PART_COLOR,
        Material::Ceramic => CERAMIC_COLOR,
        Material::Metal => METAL_COLOR,
        Material::Gold => GOLD_COLOR,
        Material::Plastic => PLASTIC_COLOR,
        Material::Glass => GLASS_COLOR,
    }
}
