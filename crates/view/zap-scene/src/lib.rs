//! The scene port: drawable primitives with layers, styles and picking ids; no renderer types.
//!
//! Plain data only, so the producer (realization) and the consumers (the `wgpu` renderer, a future SVG/PDF
//! writer, hit testing) meet without sharing a library. [`to_svg`] and [`to_pdf`] write the 2D layers as SVG and PDF, without a
//! GPU (CLI previews, snapshots). 2D geometry is integer (`Nm`, `Angle`); 3D meshes carry
//! `f32` millimeters because they come from tessellated bodies and are only ever drawn.
//!
//! Ordering is part of the contract: layers live in a map keyed by [`LayerId`] and are drawn by
//! `(z, id)`; items keep the order they were pushed in. Two scenes built from the same design compare equal
//! layer by layer, which lets a consumer redo only what changed.

pub mod board;
mod camera;
pub mod drag;
mod explode;
mod grid;
mod items;
mod layer;
mod mesh;
mod net_colors;
mod oblique;
mod pdf;
#[cfg(feature = "render")]
pub mod render;
mod scene;
pub mod schematic;
mod shape;
mod source;
mod svg;
#[cfg(feature = "serde")]
mod wire;

pub use camera::{Camera, OrbitCamera, PlanCamera, Projection, Section};
pub use explode::explode;
pub use items::Items;
pub use layer::{Layer, LayerId, LayerRole};
pub use mesh::{Body, Mesh, MeshId, Prism, Transform3};
pub use net_colors::{NetColors, faded};
pub use oblique::bodies_to_svg;
pub use pdf::{PdfOptions, to_pdf, to_pdf_with};
pub use scene::{Grid, Scene};
pub use shape::{
    Arc, Cap, Circle, Fill, HAlign, Item, PickId, Polygon, Polyline, Ring, SLANT, Shape, Style, Text, VAlign,
};
pub use source::{Source, SourceId};
pub use svg::{SvgOptions, SvgSource, to_svg, to_svg_sourced, to_svg_with};
