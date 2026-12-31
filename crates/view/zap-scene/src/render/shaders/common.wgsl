// Shared declarations, prepended to every shader module (see `pipelines.rs`).

struct Camera {
    // World millimeters to clip space (bodies).
    view_proj: mat4x4<f32>,
    // Millimeters relative to the anchor to clip space (layers).
    view_proj_rel: mat4x4<f32>,
    // The anchor in millimeters: xy its high f32 parts, zw what they miss.
    anchor: vec4<f32>,
    // x: the anchor's z in millimeters.
    anchor_z: vec4<f32>,
    // xyz: direction the light travels, normalized.
    light_dir: vec4<f32>,
    // x: 1 when the color target is an sRGB format and colors must be converted to linear.
    // y: 1 while pick indices are drawn.
    flags: vec4<u32>,
    // x: millimeters one pixel covers at clip w = 1. y: device pixels per logical pixel.
    // zw: the viewport in pixels.
    view: vec4<f32>,
    // The grid (`grid.wgsl`). xyz: spacing of three nested levels in pixels, finest first.
    // w: 0 none, 1 dots, 2 lines.
    grid_step: vec4<f32>,
    // How far the view's center lies past a line of the level, in pixels: xy level 0, zw level 1.
    grid_phase: vec4<f32>,
    // xy: the same of level 2. zw: the grid's origin on screen in pixels from the top left.
    grid_phase_origin: vec4<f32>,
    grid_color: vec4<f32>,
    // xy: cosine and sine of the view's rotation. z: -1 when mirrored, else 1.
    // w: 1 when the origin is marked.
    grid_turn: vec4<f32>,
    // A section: xyz the normal of its plane, zero without one, w how far along it the plane is, in millimeters.
    section: vec4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

fn output_color(c: vec4<f32>) -> vec4<f32> {
    if (camera.flags.x == 1u) {
        return vec4<f32>(srgb_to_linear(c.rgb), c.a);
    }
    return c;
}

// How far a point of the world (millimeters) lies in front of the section, where nothing is drawn.
fn beyond_section(p: vec3<f32>) -> f32 {
    return dot(camera.section.xyz, p) - camera.section.w;
}

fn is_cut(beyond: f32) -> bool {
    return beyond > 0.0 && dot(camera.section.xyz, camera.section.xyz) > 0.0;
}
