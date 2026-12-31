// 2D primitives of one layer. In 2D the camera matrix ignores z; in 3D the layer lies in the plane
// z = elevation (millimeters).
//
// Areas are triangles, smoothed by multisampling. Strokes are one quad per segment, widened here by the
// smoothing fringe; the fragment computes its coverage from the distance to the segment, so a line is as
// smooth at any width, and one thinner than a pixel becomes a one pixel line of less opacity. Text exists
// twice, as outlines and as glyph quads from the coverage atlas; the size on screen picks one.

struct LayerParams {
    // x: elevation in millimeters; y: how far the colors fade into the background, 0 to 1.
    params: vec4<f32>,
    // The scene's background (sRGB).
    background: vec4<f32>,
};

@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;
@group(1) @binding(0) var<uniform> layer: LayerParams;

const KIND_FILL: u32 = 0u;
const KIND_STROKE: u32 = 1u;
// Text outlines with glyph quads next to them.
const KIND_OUTLINE: u32 = 2u;
const KIND_GLYPH: u32 = 3u;
// Text outlines without quads (the atlas was full).
const KIND_OUTLINE_ONLY: u32 = 4u;

const CAP_JOINT: u32 = 0u;
const CAP_ROUND: u32 = 1u;
const CAP_SQUARE: u32 = 2u;
const CAP_BUTT: u32 = 3u;

// Cap height in pixels from which text is drawn as outlines instead of from the atlas.
const OUTLINE_FROM: f32 = 28.0;
// Opacity a line keeps however thin it gets: far out a design still shows its wires.
const FAINTEST: f32 = 0.45;

struct FlatIn {
    // Relative to `origin`, in millimeters; for a stroke the corner of its quad (-1 or 1 along, across).
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) pick: u32,
    // The item's origin in millimeters: xy high f32 parts, zw what they miss.
    @location(3) origin: vec4<f32>,
    // The second color of a hatched item; alpha 0 when it is not hatched.
    @location(4) hatch: vec4<f32>,
    // Stroke: the segment's ends. Glyph: xy the atlas texel.
    @location(5) segment: vec4<f32>,
    // Stroke: the points before and after the segment (at a joint).
    @location(6) around: vec4<f32>,
    // x: half a stroke's width. y: a text's cap height. Millimeters.
    @location(7) size: vec2<f32>,
    // Bits 0..7 the kind, 8..15 the cap at the segment's start, 16..23 at its end.
    @location(8) kind: u32,
};

struct FlatOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) @interpolate(flat) hatch: vec4<f32>,
    @location(2) @interpolate(flat) ids: vec2<u32>,
    // Stroke: millimeters from the segment's start. Glyph: the atlas texel.
    @location(3) at: vec2<f32>,
    // The segment: xy its direction, z its length, w half its width.
    @location(4) @interpolate(flat) segment: vec4<f32>,
    // The segment's ends in pixels, and the normals of the lines through them that divide a joint between
    // its two segments: xy start, zw end.
    @location(5) @interpolate(flat) ends: vec4<f32>,
    @location(6) @interpolate(flat) joints: vec4<f32>,
    // Text: the cap height in pixels.
    @location(7) @interpolate(flat) cap_px: f32,
    // Millimeters in front of the section.
    @location(8) beyond: f32,
};

fn unit(v: vec2<f32>, otherwise: vec2<f32>) -> vec2<f32> {
    let l = length(v);
    if (l > 0.0) {
        return v / l;
    }
    return otherwise;
}

// Where a point of the layer's plane is on the target, in pixels.
fn on_target(p: vec2<f32>, z: f32) -> vec2<f32> {
    let clip = camera.view_proj_rel * vec4<f32>(p, z, 1.0);
    let ndc = clip.xy / max(clip.w, 1e-6);
    return vec2<f32>(0.5 + 0.5 * ndc.x, 0.5 - 0.5 * ndc.y) * camera.view.zw;
}

// The normal of the line that halves the joint `p`, `q`, `r` at `q`, pointing on to `r`; zero where the
// stroke turns back.
fn joint_normal(p: vec2<f32>, q: vec2<f32>, r: vec2<f32>) -> vec2<f32> {
    let zero = vec2<f32>(0.0);
    return unit(unit(q - p, zero) + unit(r - q, zero), zero);
}
@vertex
fn vs_flat(input: FlatIn) -> FlatOut {
    var out: FlatOut;
    out.color = vec4<f32>(mix(input.color.rgb, layer.background.rgb, layer.params.y), input.color.a);
    out.hatch = vec4<f32>(mix(input.hatch.rgb, layer.background.rgb, layer.params.y), input.hatch.a);
    out.ids = vec2<u32>(input.pick, input.kind);
    out.at = vec2<f32>(0.0);
    out.segment = vec4<f32>(0.0);
    out.ends = vec4<f32>(0.0);
    out.joints = vec4<f32>(0.0);
    out.cap_px = 0.0;

    // Origin minus anchor, high and low parts apart: two nearby large values subtract exactly, so the
    // result is small and precise before the relative position is added.
    let offset = (input.origin.xy - camera.anchor.xy) + (input.origin.zw - camera.anchor.zw);
    let z = layer.params.x - camera.anchor_z.x;
    let kind = input.kind & 0xffu;
    var p = input.position;

    if (kind == KIND_STROKE) {
        let a = input.segment.xy;
        let b = input.segment.zw;
        let along = unit(b - a, vec2<f32>(1.0, 0.0));
        let across = vec2<f32>(-along.y, along.x);
        let end = select(b, a, input.position.x < 0.0);
        let w = (camera.view_proj_rel * vec4<f32>(offset + end, z, 1.0)).w;
        let pixel = camera.view.x * max(w, 0.0);
        // Half the drawn width and the fringe; wider in perspective, where a pixel covers more plane.
        let reach = max(input.size.x, 0.5 * pixel) + 1.5 * pixel;
        p = end + reach * (input.position.x * along + input.position.y * across);
        out.at = p - a;
        out.segment = vec4<f32>(along, length(b - a), input.size.x);
        let a_px = on_target(offset + a, z);
        let b_px = on_target(offset + b, z);
        out.ends = vec4<f32>(a_px, b_px);
        out.joints = vec4<f32>(
            joint_normal(on_target(offset + input.around.xy, z), a_px, b_px),
            joint_normal(a_px, b_px, on_target(offset + input.around.zw, z)),
        );
    }
    out.clip = camera.view_proj_rel * vec4<f32>(offset + p, z, 1.0);
    out.beyond = beyond_section(vec3<f32>(camera.anchor.xy + offset + p, layer.params.x));

    if (kind >= KIND_OUTLINE) {
        let w = (camera.view_proj_rel * vec4<f32>(offset, z, 1.0)).w;
        out.cap_px = input.size.y / max(camera.view.x * w, 1e-9);
        out.at = input.segment.xy;
        let outlines = out.cap_px >= OUTLINE_FROM || camera.flags.y == 1u;
        if ((kind == KIND_OUTLINE && !outlines) || (kind == KIND_GLYPH && outlines)) {
            // The other form of the text is drawn: all corners in one point outside the view.
            out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        }
    }
    return out;
}

// The area of a pixel on the inner side of a straight edge `t` pixels from its center, along the edge's unit
// normal `n`. Exact, so what a line covers does not ripple along it.
fn edge_area(t: f32, n: vec2<f32>) -> f32 {
    let m = abs(n);
    let longer = max(m.x, m.y);
    let shorter = min(m.x, m.y);
    // Up to `flat_part` the edge cuts two opposite sides, up to `reach` a corner.
    let flat_part = 0.5 * (longer - shorter);
    let reach = 0.5 * (longer + shorter);
    let u = abs(t);
    if (u >= reach) {
        return select(0.0, 1.0, t > 0.0);
    }
    if (u <= flat_part) {
        return 0.5 + t / longer;
    }
    let corner = (reach - u) * (reach - u) / (2.0 * longer * shorter);
    return select(corner, 1.0 - corner, t > 0.0);
}
// Millimeters one pixel covers in the plane direction `g`.
fn footprint(dx: vec2<f32>, dy: vec2<f32>, g: vec2<f32>) -> f32 {
    return max(length(vec2<f32>(dot(dx, g), dot(dy, g))), 1e-9);
}

// The part of the pixel a stroke covers, 0..1, or -1 where a joint's other segment draws. `dx`, `dy`: how
// `input.at` changes to the next pixel.
fn stroke_coverage(input: FlatOut, dx: vec2<f32>, dy: vec2<f32>) -> f32 {
    let along = input.segment.xy;
    let across = vec2<f32>(-along.y, along.x);
    let len = input.segment.z;
    let half_width = input.segment.w;
    let start_cap = (input.ids.y >> 8u) & 0xffu;
    let end_cap = (input.ids.y >> 16u) & 0xffu;
    let x = dot(input.at, along);
    let y = dot(input.at, across);

    // Each pixel around a joint belongs to one segment, or translucent strokes would show their joints.
    // Both segments compute this from the same pixel positions (interpolated ones differ by the
    // rasterizer's rounding); the sliver both draw keeps the last bit from leaving a hole.
    if (start_cap == CAP_JOINT && dot(input.clip.xy - input.ends.xy, input.joints.xy) < -0.0005) {
        return -1.0;
    }
    if (end_cap == CAP_JOINT && dot(input.clip.xy - input.ends.zw, input.joints.zw) > 0.0005) {
        return -1.0;
    }

    var beyond = 0.0;
    var cap = CAP_JOINT;
    if (x < 0.0) {
        beyond = x;
        cap = start_cap;
    } else if (x > len) {
        beyond = x - len;
        cap = end_cap;
    }
    if (cap == CAP_SQUARE || cap == CAP_BUTT) {
        beyond = 0.0;
    }
    let distance = length(vec2<f32>(beyond, y));
    let g = unit(beyond * along + y * across, across);
    let pixel = footprint(dx, dy, g);
    let drawn = max(half_width, 0.5 * pixel);
    let n = vec2<f32>(dot(dx, g), dot(dy, g)) / pixel;
    var coverage = edge_area((drawn - distance) / pixel, n) + edge_area((drawn + distance) / pixel, n) - 1.0;
    coverage *= clamp(2.0 * half_width / pixel, FAINTEST, 1.0);

    let end_pixel = footprint(dx, dy, along);
    let end_n = vec2<f32>(dot(dx, along), dot(dy, along)) / end_pixel;
    if (start_cap >= CAP_SQUARE) {
        let extra = select(0.0, half_width, start_cap == CAP_SQUARE);
        coverage *= edge_area((x + extra) / end_pixel, end_n);
    }
    if (end_cap >= CAP_SQUARE) {
        let extra = select(0.0, half_width, end_cap == CAP_SQUARE);
        coverage *= edge_area((len + extra - x) / end_pixel, end_n);
    }
    return coverage;
}

// The part of the pixel a glyph covers: four samples a quarter pixel off the center, each from the atlas
// level whose texels are half a pixel, which together is close to a box filter of the pixel.
fn glyph_coverage(at: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, cap_px: f32) -> f32 {
    let size = vec2<f32>(textureDimensions(atlas, 0));
    let lod = max(log2(0.5 * max(length(dx), length(dy))), 0.0);
    let u = 0.25 * dx;
    let v = 0.25 * dy;
    let sum = textureSampleLevel(atlas, atlas_sampler, (at + u + v) / size, lod).r
        + textureSampleLevel(atlas, atlas_sampler, (at + u - v) / size, lod).r
        + textureSampleLevel(atlas, atlas_sampler, (at - u + v) / size, lod).r
        + textureSampleLevel(atlas, atlas_sampler, (at - u - v) / size, lod).r;
    // Stems of small text cover less than a pixel and look washed out: raise the mid tones a little.
    return pow(0.25 * sum, mix(0.75, 1.0, smoothstep(6.0, 16.0, cap_px)));
}

// Text too small to read fades out instead of becoming noise. In logical pixels: what is readable depends
// on its size for the eye, not on how many device pixels it has.
fn text_opacity(cap_px: f32) -> f32 {
    return smoothstep(2.5, 5.0, cap_px / camera.view.y);
}

@fragment
fn fs_flat_color(input: FlatOut) -> @location(0) vec4<f32> {
    let dx = dpdx(input.at);
    let dy = dpdy(input.at);
    let kind = input.ids.y & 0xffu;
    var coverage = 1.0;
    if (kind == KIND_STROKE) {
        coverage = stroke_coverage(input, dx, dy);
    } else if (kind >= KIND_OUTLINE) {
        coverage = text_opacity(input.cap_px);
        if (kind == KIND_GLYPH) {
            coverage *= glyph_coverage(input.at, dx, dy, input.cap_px);
        }
    }
    // Also keeps the invisible fringe out of the depth buffer in 3D.
    if (coverage < 0.004 || is_cut(input.beyond)) {
        discard;
    }
    var color = input.color;
    // Diagonal stripes in screen pixels: as fine at every zoom, so a hatch always reads as one.
    if (input.hatch.a > 0.0 && fract((input.clip.x + input.clip.y) / (8.0 * camera.view.y)) < 0.5) {
        color = input.hatch;
    }
    return output_color(vec4<f32>(color.rgb, color.a * coverage));
}

@fragment
fn fs_flat_pick(input: FlatOut) -> @location(0) u32 {
    let dx = dpdx(input.at);
    let dy = dpdy(input.at);
    if ((input.ids.y & 0xffu) == KIND_STROKE) {
        // At least half covered, or on a line thinner than a pixel.
        let least = min(0.5, 0.5 * clamp(2.0 * input.segment.w / footprint(dx, dy, input.segment.xy), FAINTEST, 1.0));
        if (stroke_coverage(input, dx, dy) < least) {
            discard;
        }
    }
    if (is_cut(input.beyond)) {
        discard;
    }
    return input.ids.x;
}
