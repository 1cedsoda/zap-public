//! Bytes and colors for the GPU. Lengths and angles convert through `zap_base::num` (`Nm::to_mm_f64`,
//! `Angle::to_radians_f64`), except signed sweeps (below). WGSL buffers are little-endian, so every value is
//! written with `to_le_bytes`.

use zap_base::num::Angle;

/// An angle in radians without normalizing it: a sweep keeps its sign and a full turn stays a full turn,
/// which `Angle::to_radians_f64` (normalized into one turn) would not.
pub(crate) fn radians_signed(angle: Angle) -> f64 {
    angle.0 as f64 * (core::f64::consts::PI / 180_000_000.0)
}

/// Straight-alpha sRGB bytes as the shaders expect them (0..1 per channel).
pub(crate) fn rgba_f32(color: zap_base::color::Rgba) -> [f32; 4] {
    [
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
        f32::from(color.a) / 255.0,
    ]
}

pub(crate) fn push_f32s(bytes: &mut Vec<u8>, values: &[f32]) {
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}
