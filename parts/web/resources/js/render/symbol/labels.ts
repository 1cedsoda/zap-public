import type { Graphic, Pin, Pt } from '@/types/ir';
import { emptyBox, grow } from '../geometry';
import type { Box } from '../geometry';
import { DIRECTION_VECTORS, pinEnd } from './geometry';
import { pinName, plain } from './markup';

// `crates/parts/zs-target/src/svg.rs` places names by the same rules and numbers; change both.
export const NAME_SIZE = 0.8;
export const NUMBER_SIZE = 0.6;
const CHAR = 0.6;
const CAP = 0.72;
const INSET = 0.5;
const CLEAR = 0.25;

export type NameLabel = { at: Pt; anchor: 'start' | 'end'; vertical: boolean; middle: boolean; box: Box };

/**
 * Where each pin's name goes. Inside the body, next to the pin end, when the body has room for it. A diode
 * or a transistor has none: its names would lie on the drawing and on each other, so they go beside the
 * pin line, across from the number.
 */
export function nameLabels(pins: Pin[], body: Graphic[]): (NameLabel | null)[] {
    const named = pins.map((pin) => pinName(pin.name) !== '');
    const inner = pins.map(inside);
    const fits = pins.map(
        (pin, i) =>
            named[i] &&
            body.some((graphic) => holds(graphic, inner[i].box)) &&
            !pins.some(
                (other, j) => j !== i && named[j] && !stacked(pin, other) && overlap(inner[i].box, inner[j].box),
            ),
    );
    // In an open symbol one name inside and one outside would look like two kinds of pin.
    const open = !body.some((graphic) => graphic.kind === 'rect');
    const moveAll = open && named.some((has, i) => has && !fits[i]);
    return pins.map((pin, i) => (!named[i] ? null : fits[i] && !moveAll ? inner[i] : beside(pin)));
}

function width(pin: Pin): number {
    return plain(pin.name).length * CHAR * NAME_SIZE;
}

function inside(pin: Pin): NameLabel {
    const d = DIRECTION_VECTORS[pin.direction];
    const end = pinEnd(pin);
    const at = { x: end.x + d.x * INSET, y: end.y + d.y * INSET };
    const w = width(pin);
    const half = NAME_SIZE / 2;
    const vertical = d.x === 0;
    const across = vertical ? { x: half, y: 0 } : { x: 0, y: half };
    return {
        at,
        anchor: d.x + d.y > 0 ? 'start' : 'end',
        vertical,
        middle: true,
        box: boxOf(
            { x: at.x - across.x, y: at.y - across.y },
            { x: at.x + d.x * w + across.x, y: at.y + d.y * w + across.y },
        ),
    };
}

/** Ends at the body and grows away from it, so a long name never runs into the drawing. */
function beside(pin: Pin): NameLabel {
    const d = DIRECTION_VECTORS[pin.direction];
    const end = pinEnd(pin);
    const w = width(pin);
    const cap = NAME_SIZE * CAP;
    if (d.x === 0) {
        const at = { x: end.x + CLEAR + cap, y: end.y - d.y * 0.1 };
        return {
            at,
            anchor: d.y > 0 ? 'end' : 'start',
            vertical: true,
            middle: false,
            box: boxOf({ x: end.x + CLEAR, y: at.y }, { x: at.x, y: at.y - d.y * w }),
        };
    }
    const at = { x: end.x - d.x * 0.1, y: end.y - CLEAR - cap };
    return {
        at,
        anchor: d.x > 0 ? 'end' : 'start',
        vertical: false,
        middle: false,
        box: boxOf(at, { x: at.x - d.x * w, y: at.y + cap }),
    };
}

function boxOf(a: Pt, b: Pt): Box {
    return grow(grow(emptyBox(), a), b);
}

function stacked(a: Pin, b: Pin): boolean {
    return a.name === b.name && a.at.x === b.at.x && a.at.y === b.at.y;
}

function overlap(a: Box, b: Box): boolean {
    return a.lo.x < b.hi.x && b.lo.x < a.hi.x && a.lo.y < b.hi.y && b.lo.y < a.hi.y;
}

function holds(graphic: Graphic, box: Box): boolean {
    if (graphic.kind === 'rect') {
        const r = boxOf(graphic.a, graphic.b);
        return r.lo.x <= box.lo.x && r.hi.x >= box.hi.x && r.lo.y <= box.lo.y && r.hi.y >= box.hi.y;
    }
    if (graphic.kind !== 'poly') return false;
    const corners = [box.lo, { x: box.hi.x, y: box.lo.y }, box.hi, { x: box.lo.x, y: box.hi.y }];
    return corners.every((corner) => within(corner, graphic.points));
}

function within(p: Pt, polygon: Pt[]): boolean {
    let odd = false;
    polygon.forEach((a, i) => {
        const b = polygon[(i + 1) % polygon.length];
        if (a.y > p.y !== b.y > p.y && p.x < ((b.x - a.x) * (p.y - a.y)) / (b.y - a.y) + a.x) odd = !odd;
    });
    return odd;
}
