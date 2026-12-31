//! wgpu adapter of the scene port: 2D and 3D drawing, picking, image output, on the host UI's device.
//!
//! [`Renderer::prepare`] turns a [`crate::Scene`] into GPU buffers, re-tessellating only the pieces of layers whose
//! items or color changed and uploading each mesh id once; it takes a scene whole or not at all.
//! [`Renderer::render`] draws into a view the caller owns (a texture the host UI shows, or a surface) and
//! [`Renderer::encode_into`] into the host's command encoder; [`Renderer::request_image`] draws offscreen
//! and reads RGBA back, [`Renderer::request_pick`] draws pick indices into an `R32Uint` target and reads one
//! pixel, both polled once per frame so they work on WebGL2 too (`render_image` and `pick` wait instead).
//! Layers are drawn relative to the camera so deep zoom far from the origin does not jitter (see `tess`).
//!
//! The same scene is drawn by either camera: [`crate::Camera::Plan`] draws the layers by z order with
//! alpha blending and no bodies; [`crate::Camera::Orbit`] draws bodies (depth-tested, lit by one light)
//! and the layers as planes at their elevation. Text items are glyph
//! outlines of one embedded face, filled like polygons (`text`), so canvases need no host text.

mod atlas;
mod camera;
mod error;
mod mesh;
mod picks;
mod pieces;
mod pipelines;
mod readback;
mod renderer;
mod tess;
mod text;
mod units;

pub use error::RenderError;
pub use picks::Hit;
pub use renderer::{DEFAULT_TOLERANCE_MM, Image, ImageRequest, PickRequest, Prepared, Renderer};
pub use text::text_extent_nm;

/// Size of a render target in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

impl Viewport {
    pub const fn new(width: u32, height: u32) -> Viewport {
        Viewport { width, height }
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}
