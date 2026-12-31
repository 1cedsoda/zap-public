// Pure geometry shared by the SVG and three.js renderers. Everything here works in IR coordinates
// (y up); only the drawing code flips y for the screen.

import type { Drawn, Footprint, Graphic, Layer, Pad, Pt, Role } from '@/types/ir';
import { natural } from '@/types/ir';

export type Box = { lo: Pt; hi: Pt };

export function emptyBox(): Box {
    return { lo: { x: Infinity, y: Infinity }, hi: { x: -Infinity, y: -Infinity } };
}

export function grow(box: Box, p: Pt): Box {
    return {
        lo: { x: Math.min(box.lo.x, p.x), y: Math.min(box.lo.y, p.y) },
        hi: { x: Math.max(box.hi.x, p.x), y: Math.max(box.hi.y, p.y) },
    };
}

export function isEmpty(box: Box): boolean {
    return box.lo.x > box.hi.x || box.lo.y > box.hi.y;
}

export function union(a: Box, b: Box): Box {
    if (isEmpty(a)) return b;
    if (isEmpty(b)) return a;
    return grow(grow(a, b.lo), b.hi);
}

export function rotate(p: Pt, degrees: number): Pt {
    const r = (degrees * Math.PI) / 180;
    const c = Math.cos(r);
    const s = Math.sin(r);
    return { x: p.x * c - p.y * s, y: p.x * s + p.y * c };
}

/** Point `p` of the pad's own frame (centred, unrotated) in footprint coordinates. */
export function padToFootprint(pad: Pad, p: Pt): Pt {
    const r = rotate(p, pad.rotation);
    return { x: pad.at.x + r.x, y: pad.at.y + r.y };
}

/** A pad's outline in its own frame, as a closed polygon. Circles and rounded corners are sampled. */
export function padOutline(pad: Pad, segments = 24): Pt[] {
    const w = pad.size.x;
    const h = pad.size.y;
    switch (pad.shape.shape) {
        case 'rect':
            return rectPoints(w, h);
        case 'round_rect':
            return roundRectPoints(w, h, cornerRadius(pad), segments);
        case 'oval':
            return roundRectPoints(w, h, Math.min(w, h) / 2, segments);
        case 'circle': {
            const r = Math.min(w, h) / 2;
            return Array.from({ length: segments }, (_, i) => {
                const a = (2 * Math.PI * i) / segments;
                return { x: r * Math.cos(a), y: r * Math.sin(a) };
            });
        }
        case 'trapezoid':
            return trapezoidPoints(w, h, pad.shape.delta);
        case 'polygon':
            return pad.shape.points;
    }
}

/** Corner radius of a rounded rectangle: the ratio is of the shorter side (KiCad's convention). */
export function cornerRadius(pad: Pad): number {
    if (pad.shape.shape !== 'round_rect') return 0;
    const ratio = Math.min(Math.max(pad.shape.ratio, 0), 0.5);
    return ratio * Math.min(pad.size.x, pad.size.y);
}

export function rectPoints(w: number, h: number): Pt[] {
    return [
        { x: -w / 2, y: -h / 2 },
        { x: w / 2, y: -h / 2 },
        { x: w / 2, y: h / 2 },
        { x: -w / 2, y: h / 2 },
    ];
}

function roundRectPoints(w: number, h: number, r: number, segments: number): Pt[] {
    if (r <= 0) return rectPoints(w, h);
    const steps = Math.max(2, Math.round(segments / 4));
    const corners: [number, number, number][] = [
        [w / 2 - r, h / 2 - r, 0],
        [-w / 2 + r, h / 2 - r, 90],
        [-w / 2 + r, -h / 2 + r, 180],
        [w / 2 - r, -h / 2 + r, 270],
    ];
    return corners.flatMap(([cx, cy, start]) =>
        Array.from({ length: steps + 1 }, (_, i) => {
            const a = ((start + (90 * i) / steps) * Math.PI) / 180;
            return { x: cx + r * Math.cos(a), y: cy + r * Math.sin(a) };
        }),
    );
}

/**
 * KiCad's `rect_delta`: `delta.x` makes the left and right edges differ in height, `delta.y` the top and
 * bottom edges differ in width (half the delta on each side).
 */
export function trapezoidPoints(w: number, h: number, delta: Pt): Pt[] {
    const dx = delta.x / 2;
    const dy = delta.y / 2;
    return [
        { x: -w / 2 + dy, y: -h / 2 - dx },
        { x: w / 2 - dy, y: -h / 2 + dx },
        { x: w / 2 + dy, y: h / 2 - dx },
        { x: -w / 2 - dy, y: h / 2 + dx },
    ];
}

/** A pad's outline in footprint coordinates. */
export function padPolygon(pad: Pad, segments = 24): Pt[] {
    return padOutline(pad, segments).map((p) => padToFootprint(pad, p));
}

export function padBox(pad: Pad): Box {
    return padPolygon(pad, 8).reduce(grow, emptyBox());
}

/** The circle through three points, or null when they are collinear. */
export function circleThrough(a: Pt, b: Pt, c: Pt): { center: Pt; radius: number } | null {
    const d = 2 * (a.x * (b.y - c.y) + b.x * (c.y - a.y) + c.x * (a.y - b.y));
    if (Math.abs(d) < 1e-12) return null;
    const a2 = a.x * a.x + a.y * a.y;
    const b2 = b.x * b.x + b.y * b.y;
    const c2 = c.x * c.x + c.y * c.y;
    const center = {
        x: (a2 * (b.y - c.y) + b2 * (c.y - a.y) + c2 * (a.y - b.y)) / d,
        y: (a2 * (c.x - b.x) + b2 * (a.x - c.x) + c2 * (b.x - a.x)) / d,
    };
    return { center, radius: Math.hypot(a.x - center.x, a.y - center.y) };
}

export type ArcParams = { center: Pt; radius: number; largeArc: boolean; sweep: boolean };

/**
 * SVG arc flags for the arc from `start` through `mid` to `end`, in the coordinates the points are given
 * in. `sweep` is SVG's sweep flag (towards increasing angle in those coordinates).
 */
export function arcThrough(start: Pt, mid: Pt, end: Pt): ArcParams | null {
    const circle = circleThrough(start, mid, end);
    if (!circle) return null;
    const cross = (mid.x - start.x) * (end.y - start.y) - (mid.y - start.y) * (end.x - start.x);
    const sweep = cross > 0;
    const angle = (p: Pt) => Math.atan2(p.y - circle.center.y, p.x - circle.center.x);
    let span = angle(end) - angle(start);
    if (sweep) {
        while (span < 0) span += 2 * Math.PI;
    } else {
        while (span > 0) span -= 2 * Math.PI;
    }
    return { ...circle, largeArc: Math.abs(span) > Math.PI, sweep };
}

/** Points along an arc through three points, for renderers without native arcs. */
export function arcPoints(start: Pt, mid: Pt, end: Pt, segments = 24): Pt[] {
    const arc = arcThrough(start, mid, end);
    if (!arc) return [start, mid, end];
    const a0 = Math.atan2(start.y - arc.center.y, start.x - arc.center.x);
    let span = Math.atan2(end.y - arc.center.y, end.x - arc.center.x) - a0;
    if (arc.sweep) {
        while (span < 0) span += 2 * Math.PI;
    } else {
        while (span > 0) span -= 2 * Math.PI;
    }
    return Array.from({ length: segments + 1 }, (_, i) => {
        const a = a0 + (span * i) / segments;
        return { x: arc.center.x + arc.radius * Math.cos(a), y: arc.center.y + arc.radius * Math.sin(a) };
    });
}

export function graphicBox(graphic: Graphic): Box {
    const box = emptyBox();
    switch (graphic.kind) {
        case 'line':
        case 'rect':
            return grow(grow(box, graphic.a), graphic.b);
        case 'circle':
            return grow(
                grow(box, { x: graphic.center.x - graphic.radius, y: graphic.center.y - graphic.radius }),
                { x: graphic.center.x + graphic.radius, y: graphic.center.y + graphic.radius },
            );
        case 'arc':
            return arcPoints(graphic.start, graphic.mid, graphic.end, 16).reduce(grow, box);
        case 'poly':
            return graphic.points.reduce(grow, box);
        case 'text':
            return grow(box, graphic.at);
    }
}

export function footprintBox(footprint: Footprint, visible: (layer: Layer) => boolean = () => true): Box {
    let box = emptyBox();
    for (const pad of footprint.pads) box = union(box, padBox(pad));
    for (const drawn of footprint.graphics) {
        if (visible(drawn.layer)) box = union(box, graphicBox(drawn.graphic));
    }
    return isEmpty(box) ? { lo: { x: -1, y: -1 }, hi: { x: 1, y: 1 } } : box;
}

/** The SVG viewBox (screen coordinates, y down) around a box in IR coordinates, with a margin. */
export function viewBoxOf(box: Box, margin = 0.1, minSize = 1): [number, number, number, number] {
    const w = Math.max(box.hi.x - box.lo.x, minSize);
    const h = Math.max(box.hi.y - box.lo.y, minSize);
    const m = Math.max(w, h) * margin;
    const cx = (box.lo.x + box.hi.x) / 2;
    const cy = -(box.lo.y + box.hi.y) / 2;
    return [cx - w / 2 - m, cy - h / 2 - m, w + 2 * m, h + 2 * m];
}

/** Zoom a viewBox by `factor` (<1 zooms in) around a point given in viewBox coordinates. */
export function zoomViewBox(
    [x, y, w, h]: [number, number, number, number],
    factor: number,
    at: Pt,
): [number, number, number, number] {
    return [at.x - (at.x - x) * factor, at.y - (at.y - y) * factor, w * factor, h * factor];
}

export type Measurement = { dx: number; dy: number; distance: number };

/** The distance between two points in IR coordinates. */
export function measure(a: Pt, b: Pt): Measurement {
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    return { dx, dy, distance: Math.hypot(dx, dy) };
}

export type RoleToggles = Record<Role, boolean>;

export const DEFAULT_ROLES: RoleToggles = {
    copper: true,
    paste: false,
    mask: false,
    silkscreen: true,
    fabrication: true,
    courtyard: true,
    keepout: false,
    assembly: false,
};

export function hasRole(layers: Layer[], role: Role): boolean {
    return layers.some((layer) => layer.role === role);
}

export function graphicsByRole(footprint: Footprint, role: Role): Drawn[] {
    return footprint.graphics.filter((drawn) => drawn.layer.role === role);
}

/** Distinct copper pad numbers, sorted naturally (`Footprint::terminals`). */
export function terminals(footprint: Footprint): string[] {
    const numbers = footprint.pads
        .filter((pad) => hasRole(pad.layers, 'copper') && pad.number !== '')
        .map((pad) => pad.number);
    return [...new Set(numbers)].sort(natural);
}

export type PadChange = {
    number: string;
    change: 'only_a' | 'only_b' | 'moved' | 'resized' | 'shape' | 'drill';
    detail: string;
};

const TOLERANCE = 0.01;

/** Differences between two footprints, matched by pad number. Pads without a number are ignored. */
export function padDiff(a: Footprint, b: Footprint, tolerance = TOLERANCE): PadChange[] {
    const group = (footprint: Footprint) => {
        const map = new Map<string, Pad[]>();
        for (const pad of footprint.pads) {
            if (pad.number === '') continue;
            map.set(pad.number, [...(map.get(pad.number) ?? []), pad]);
        }
        return map;
    };
    const left = group(a);
    const right = group(b);
    const numbers = [...new Set([...left.keys(), ...right.keys()])].sort(natural);
    const changes: PadChange[] = [];
    for (const number of numbers) {
        const pa = left.get(number);
        const pb = right.get(number);
        if (!pa) {
            changes.push({ number, change: 'only_b', detail: `${pb!.length} pad(s) only in B` });
            continue;
        }
        if (!pb) {
            changes.push({ number, change: 'only_a', detail: `${pa.length} pad(s) only in A` });
            continue;
        }
        const count = Math.min(pa.length, pb.length);
        for (let i = 0; i < count; i++) {
            const [x, y] = [pa[i], pb[i]];
            const moved = measure(x.at, y.at).distance;
            if (moved > tolerance) {
                changes.push({ number, change: 'moved', detail: `moved ${moved.toFixed(3)} mm` });
            }
            const [wx, hx] = rotatedSize(x);
            const [wy, hy] = rotatedSize(y);
            if (Math.abs(wx - wy) > tolerance || Math.abs(hx - hy) > tolerance) {
                changes.push({
                    number,
                    change: 'resized',
                    detail: `${wx.toFixed(3)}×${hx.toFixed(3)} → ${wy.toFixed(3)}×${hy.toFixed(3)} mm`,
                });
            }
            if (x.shape.shape !== y.shape.shape) {
                changes.push({ number, change: 'shape', detail: `${x.shape.shape} → ${y.shape.shape}` });
            }
            const da = x.drill?.diameter ?? 0;
            const db = y.drill?.diameter ?? 0;
            if (Math.abs(da - db) > tolerance) {
                changes.push({ number, change: 'drill', detail: `drill ${da} → ${db} mm` });
            }
        }
        if (pa.length !== pb.length) {
            changes.push({ number, change: pa.length > pb.length ? 'only_a' : 'only_b', detail: `${pa.length} vs ${pb.length} pads` });
        }
    }
    return changes;
}

/** Width and height of a pad as seen on the board, for rotations in steps of 90°. */
export function rotatedSize(pad: Pad): [number, number] {
    const quarter = Math.round(pad.rotation / 90);
    return Math.abs(quarter) % 2 === 1 ? [pad.size.y, pad.size.x] : [pad.size.x, pad.size.y];
}

export function svgPoints(points: Pt[]): string {
    return points.map((p) => `${round(p.x)},${round(p.y)}`).join(' ');
}

export function round(n: number): number {
    return Math.round(n * 1e4) / 1e4;
}
