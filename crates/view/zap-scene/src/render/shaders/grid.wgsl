// The grid behind the 2D layers: three nested levels whose weight follows their spacing on screen, so
// steps fade in and out while zooming instead of popping, and the marker of the grid's origin.

@vertex
fn vs_grid(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle over the whole viewport.
    let x = f32(i32(index & 1u) * 4 - 1);
    let y = f32(i32(index >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

// Distance in pixels from `u` (pixels from the view's center along a world axis) to the nearest line.
// Unrotated, lines are moved to pixel centers: a one pixel line covers one pixel, not two halves.
fn line_distance(u: f32, spacing: f32, phase: f32, center: f32, direction: f32) -> f32 {
    let nearest = floor((u + phase) / spacing + 0.5) * spacing - phase;
    if (camera.grid_turn.x > 0.999999) {
        let at = floor(center + direction * nearest) + 0.5;
        return abs(center + direction * u - at);
    }
    return abs(u - nearest);
}

fn level(u: vec2<f32>, spacing: f32, phase: vec2<f32>) -> f32 {
    let ratio = camera.view.y;
    let center = camera.view.zw * 0.5;
    let d = vec2<f32>(
        line_distance(u.x, spacing, phase.x, center.x, camera.grid_turn.z),
        line_distance(u.y, spacing, phase.y, center.y, -1.0),
    );
    let logical = spacing / ratio;
    let weight = 0.5 * smoothstep(7.0, 16.0, logical) + 0.5 * smoothstep(40.0, 100.0, logical);
    if (camera.grid_step.w > 1.5) {
        let lines = clamp(vec2<f32>(0.5 * ratio + 0.5) - d, vec2<f32>(0.0), vec2<f32>(1.0));
        return 0.5 * weight * max(lines.x, lines.y);
    }
    return weight * clamp(ratio + 0.5 - length(d), 0.0, 1.0);
}

fn origin_marker(at: vec2<f32>) -> f32 {
    let ratio = camera.view.y;
    let d = abs(at - (floor(camera.grid_phase_origin.zw) + vec2<f32>(0.5)));
    let arms = clamp(vec2<f32>(0.5 * ratio + 0.5) - d, vec2<f32>(0.0), vec2<f32>(1.0));
    let reach = clamp(vec2<f32>(10.0 * ratio + 0.5) - d, vec2<f32>(0.0), vec2<f32>(1.0));
    let ring = clamp(0.5 * ratio + 0.5 - abs(length(d) - 5.0 * ratio), 0.0, 1.0);
    return max(ring, max(arms.x * reach.y, arms.y * reach.x));
}

@fragment
fn fs_grid(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let center = camera.view.zw * 0.5;
    let s = vec2<f32>((at.x - center.x) * camera.grid_turn.z, center.y - at.y);
    let turn = camera.grid_turn.xy;
    let u = vec2<f32>(turn.x * s.x + turn.y * s.y, turn.x * s.y - turn.y * s.x);
    var coverage = max(
        level(u, camera.grid_step.x, camera.grid_phase.xy),
        max(
            level(u, camera.grid_step.y, camera.grid_phase.zw),
            level(u, camera.grid_step.z, camera.grid_phase_origin.xy),
        ),
    );
    if (camera.grid_turn.w > 0.5) {
        coverage = max(coverage, origin_marker(at.xy));
    }
    return output_color(vec4<f32>(camera.grid_color.rgb, camera.grid_color.a * coverage));
}
