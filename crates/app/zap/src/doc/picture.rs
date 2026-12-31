//! Pictures of a scene from the GPU renderer, without a window; a software adapter is enough.

use std::sync::OnceLock;

use zap_scene::render::{Renderer, Viewport};
use zap_scene::{Camera, Scene};

use crate::doc::DocError;

/// Whether this machine can draw pictures. Looked up once per process.
pub fn is_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| pollster::block_on(Renderer::headless()).is_ok())
}

/// `scene` as `camera` sees it, as PNG of `size` pixels.
pub fn png(scene: &Scene, camera: &Camera, size: (u32, u32)) -> Result<Vec<u8>, DocError> {
    let mut renderer = pollster::block_on(Renderer::headless()).map_err(|e| DocError::render(e))?;
    renderer.prepare(scene).map_err(|e| DocError::render(e))?;
    let image = pollster::block_on(renderer.render_image(camera, Viewport::new(size.0, size.1)))
        .map_err(|e| DocError::render(e))?;
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| DocError::png(e))?;
    writer
        .write_image_data(&image.rgba)
        .map_err(|e| DocError::png(e))?;
    writer.finish().map_err(|e| DocError::png(e))?;
    Ok(out)
}
