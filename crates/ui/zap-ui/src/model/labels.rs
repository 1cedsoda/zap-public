//! Where world points land on the screen of a 2D canvas (`zap_scene::render` draws the text items itself).

use zap_base::num::Point2;
use zap_scene::PlanCamera;

use zap_client::Viewport;

/// The pixel of a world point (top-left origin, y down) under an unrotated camera.
pub fn to_screen(camera: &PlanCamera, viewport: Viewport, p: Point2) -> (f32, f32) {
    let npp = camera.nm_per_pixel.0.max(1) as f64;
    let mut dx = (p.x.0 - camera.center.x.0) as f64 / npp;
    if camera.mirror {
        dx = -dx;
    }
    let dy = (p.y.0 - camera.center.y.0) as f64 / npp;
    (
        (f64::from(viewport.width) / 2.0 + dx) as f32,
        (f64::from(viewport.height) / 2.0 - dy) as f32,
    )
}
